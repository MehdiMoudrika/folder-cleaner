use crate::catalog::Catalog;
use crate::config::{Config, RuleConfig};
use crate::safety::{self, SafetyPolicy};
use crate::scan::ScannedFile;
use crate::{Error, Result};
use chrono::{DateTime, Local, NaiveDate};
use globset::{Glob, GlobMatcher};
use regex::Regex;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// A rule with pre-compiled matchers. All present conditions must match.
pub struct CompiledRule {
    pub name: String,
    /// Destination folder template ({year}/{month} tokens allowed).
    pub destination: String,
    extensions: Option<HashSet<String>>,
    name_glob: Option<GlobMatcher>,
    name_regex: Option<Regex>,
    min_size: Option<u64>,
    max_size: Option<u64>,
    modified_after: Option<NaiveDate>,
    modified_before: Option<NaiveDate>,
    created_after: Option<NaiveDate>,
    created_before: Option<NaiveDate>,
    source_under: Option<PathBuf>,
}

pub struct RuleSet {
    pub rules: Vec<CompiledRule>,
}

/// Compile the ordered rule set: user rules first (they always win), then
/// per-extension `[filetypes]` overrides sorted by extension, then catalog
/// categories filling every extension no override touched.
pub fn compile(cfg: &Config, policy: &SafetyPolicy) -> Result<RuleSet> {
    let mut rules = cfg
        .rules
        .iter()
        .map(|r| compile_rule(r, policy))
        .collect::<Result<Vec<_>>>()?;

    // Normalise keys and keep deterministic (BTreeMap) order.
    let mut overrides: BTreeMap<String, String> = BTreeMap::new();
    for (ext, dest) in &cfg.filetypes {
        let key = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if !key.is_empty() {
            overrides.insert(key, dest.clone());
        }
    }

    for (ext, dest) in &overrides {
        // An empty destination is a deliberate "leave this type alone".
        if dest.trim().is_empty() {
            continue;
        }
        let rule = RuleConfig {
            name: format!("Override: {ext}"),
            extensions: vec![ext.clone()],
            destination: dest.clone(),
            ..Default::default()
        };
        rules.push(compile_rule(&rule, policy)?);
    }

    let catalog = Catalog::builtin();
    for category in &catalog.categories {
        let extensions: Vec<String> = category
            .extensions
            .iter()
            .filter(|e| !overrides.contains_key(*e))
            .cloned()
            .collect();
        if extensions.is_empty() {
            continue;
        }
        let rule = RuleConfig {
            name: format!("Catalog: {}", category.label),
            extensions,
            destination: category.destination.clone(),
            ..Default::default()
        };
        rules.push(compile_rule(&rule, policy)?);
    }

    Ok(RuleSet { rules })
}

fn compile_rule(r: &RuleConfig, policy: &SafetyPolicy) -> Result<CompiledRule> {
    let err = |reason: String| Error::Rule {
        name: r.name.clone(),
        reason,
    };
    if r.destination.trim().is_empty() {
        return Err(err("destination is empty".into()));
    }
    let extensions = if r.extensions.is_empty() {
        None
    } else {
        Some(
            r.extensions
                .iter()
                .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                .collect::<HashSet<String>>(),
        )
    };
    let name_glob = match &r.name_glob {
        Some(g) => Some(
            Glob::new(g)
                .map_err(|e| err(format!("bad glob: {e}")))?
                .compile_matcher(),
        ),
        None => None,
    };
    let name_regex = match &r.name_regex {
        Some(p) => Some(Regex::new(p).map_err(|e| err(format!("bad regex: {e}")))?),
        None => None,
    };
    let parse_date = |s: &str| {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|e| err(format!("bad date '{s}': {e}")))
    };
    let modified_after = r.modified_after.as_deref().map(parse_date).transpose()?;
    let modified_before = r.modified_before.as_deref().map(parse_date).transpose()?;
    let created_after = r.created_after.as_deref().map(parse_date).transpose()?;
    let created_before = r.created_before.as_deref().map(parse_date).transpose()?;
    let source_under = r.source_under.as_ref().map(|p| safety::canonical_lossy(p));

    let dest_path = Path::new(&r.destination);
    if dest_path.is_absolute() && policy.is_protected(dest_path) {
        return Err(err(format!(
            "destination {} is under a protected path",
            r.destination
        )));
    }

    Ok(CompiledRule {
        name: r.name.clone(),
        destination: r.destination.clone(),
        extensions,
        name_glob,
        name_regex,
        min_size: r.min_size,
        max_size: r.max_size,
        modified_after,
        modified_before,
        created_after,
        created_before,
        source_under,
    })
}

impl CompiledRule {
    pub fn matches(&self, f: &ScannedFile) -> bool {
        if let Some(exts) = &self.extensions {
            let ext = f
                .path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            match ext {
                Some(e) if exts.contains(&e) => {}
                _ => return false,
            }
        }
        let name = f.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if let Some(g) = &self.name_glob {
            if !g.is_match(name) {
                return false;
            }
        }
        if let Some(re) = &self.name_regex {
            if !re.is_match(name) {
                return false;
            }
        }
        if let Some(min) = self.min_size {
            if f.size < min {
                return false;
            }
        }
        if let Some(max) = self.max_size {
            if f.size > max {
                return false;
            }
        }
        let mdate = DateTime::<Local>::from(f.modified).date_naive();
        if let Some(d) = self.modified_after {
            if mdate < d {
                return false;
            }
        }
        if let Some(d) = self.modified_before {
            if mdate > d {
                return false;
            }
        }
        if self.created_after.is_some() || self.created_before.is_some() {
            let cdate = match f.created {
                Some(c) => DateTime::<Local>::from(c).date_naive(),
                None => return false,
            };
            if let Some(d) = self.created_after {
                if cdate < d {
                    return false;
                }
            }
            if let Some(d) = self.created_before {
                if cdate > d {
                    return false;
                }
            }
        }
        if let Some(p) = &self.source_under {
            if !f.path.starts_with(p) {
                return false;
            }
        }
        true
    }
}

impl RuleSet {
    /// Ordered rules: first match wins.
    pub fn first_match(&self, f: &ScannedFile) -> Option<&CompiledRule> {
        self.rules.iter().find(|r| r.matches(f))
    }
}

/// Render a destination FOLDER from a template. Relative folders join the
/// scan root; absolute folders are kept. {year}/{month} come from the file's
/// local modified time.
pub fn render_destination(template: &str, f: &ScannedFile, root: &Path) -> PathBuf {
    let dt = DateTime::<Local>::from(f.modified);
    let s = template
        .replace("{year}", &dt.format("%Y").to_string())
        .replace("{month}", &dt.format("%m").to_string());
    let s = s.replace('/', std::path::MAIN_SEPARATOR_STR);
    let p = PathBuf::from(s);
    let joined = if p.is_absolute() { p } else { root.join(p) };
    safety::normalize_lexical(&joined)
}
