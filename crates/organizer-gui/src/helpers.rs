use organizer_core::config::RuleConfig;
use organizer_core::plan::Action;
use std::path::PathBuf;

pub fn parse_extensions(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in s.split(',') {
        let e = part.trim().trim_start_matches('.').to_ascii_lowercase();
        if !e.is_empty() && !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

pub fn format_extensions(exts: &[String]) -> String {
    exts.join(", ")
}

/// All-string mirror of RuleConfig for text editing in the GUI.
#[derive(Debug, Clone, Default)]
pub struct RuleDraft {
    pub name: String,
    pub extensions: String,
    pub destination: String,
    pub name_glob: String,
    pub name_regex: String,
    pub min_size: String,
    pub max_size: String,
    pub modified_after: String,
    pub modified_before: String,
    pub created_after: String,
    pub created_before: String,
    pub source_under: String,
}

pub fn rule_to_draft(r: &RuleConfig) -> RuleDraft {
    fn opt<T: ToString>(v: &Option<T>) -> String {
        v.as_ref().map(|x| x.to_string()).unwrap_or_default()
    }
    RuleDraft {
        name: r.name.clone(),
        extensions: format_extensions(&r.extensions),
        destination: r.destination.clone(),
        name_glob: opt(&r.name_glob),
        name_regex: opt(&r.name_regex),
        min_size: opt(&r.min_size),
        max_size: opt(&r.max_size),
        modified_after: opt(&r.modified_after),
        modified_before: opt(&r.modified_before),
        created_after: opt(&r.created_after),
        created_before: opt(&r.created_before),
        source_under: r
            .source_under
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
    }
}

pub fn draft_to_rule(d: &RuleDraft) -> Result<RuleConfig, String> {
    fn opt(s: &str) -> Option<String> {
        let t = s.trim();
        if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        }
    }
    fn num(label: &str, s: &str) -> Result<Option<u64>, String> {
        match opt(s) {
            None => Ok(None),
            Some(v) => v
                .parse::<u64>()
                .map(Some)
                .map_err(|_| format!("{label} must be a whole number of bytes, got '{v}'")),
        }
    }
    let name = d.name.trim();
    let destination = d.destination.trim();
    if name.is_empty() {
        return Err("rule name cannot be empty".into());
    }
    if destination.is_empty() {
        return Err(format!("rule '{name}' needs a destination folder"));
    }
    let min_size = num("min size", &d.min_size)?;
    let max_size = num("max size", &d.max_size)?;
    if let (Some(a), Some(b)) = (min_size, max_size) {
        if a > b {
            return Err(format!("rule '{name}': min size {a} is larger than max size {b}"));
        }
    }
    Ok(RuleConfig {
        name: name.to_string(),
        extensions: parse_extensions(&d.extensions),
        name_glob: opt(&d.name_glob),
        name_regex: opt(&d.name_regex),
        min_size,
        max_size,
        modified_after: opt(&d.modified_after),
        modified_before: opt(&d.modified_before),
        created_after: opt(&d.created_after),
        created_before: opt(&d.created_before),
        source_under: opt(&d.source_under).map(PathBuf::from),
        destination: destination.to_string(),
    })
}

pub fn selected_actions(rows: &[(bool, Action)]) -> Vec<Action> {
    rows.iter()
        .filter(|(on, _)| *on)
        .map(|(_, a)| a.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_extensions_mixed_case_dots_spaces() {
        assert_eq!(
            parse_extensions(" PDF, .doc ,txt ,, "),
            vec!["pdf".to_string(), "doc".to_string(), "txt".to_string()]
        );
        assert!(parse_extensions("").is_empty());
    }

    #[test]
    fn format_extensions_joins() {
        assert_eq!(
            format_extensions(&["pdf".into(), "txt".into()]),
            "pdf, txt"
        );
    }

    #[test]
    fn draft_roundtrip_preserves_all_fields() {
        let r = RuleConfig {
            name: "Invoices".into(),
            extensions: vec!["pdf".into()],
            name_glob: Some("invoice_*".into()),
            name_regex: Some(r"^i\d+$".into()),
            min_size: Some(10),
            max_size: Some(200),
            modified_after: Some("2025-01-01".into()),
            modified_before: Some("2026-01-01".into()),
            created_after: Some("2024-01-01".into()),
            created_before: None,
            source_under: Some(PathBuf::from(r"C:\downloads")),
            destination: "Docs/{year}".into(),
        };
        let d = rule_to_draft(&r);
        let back = draft_to_rule(&d).unwrap();
        assert_eq!(back.name, r.name);
        assert_eq!(back.extensions, r.extensions);
        assert_eq!(back.name_glob, r.name_glob);
        assert_eq!(back.name_regex, r.name_regex);
        assert_eq!(back.min_size, r.min_size);
        assert_eq!(back.max_size, r.max_size);
        assert_eq!(back.modified_after, r.modified_after);
        assert_eq!(back.created_after, r.created_after);
        assert_eq!(back.created_before, r.created_before);
        assert_eq!(back.source_under, r.source_under);
        assert_eq!(back.destination, r.destination);
    }

    #[test]
    fn draft_empty_options_become_none() {
        let d = RuleDraft {
            name: "X".into(),
            destination: "Y".into(),
            ..Default::default()
        };
        let r = draft_to_rule(&d).unwrap();
        assert!(r.name_glob.is_none());
        assert!(r.name_regex.is_none());
        assert!(r.min_size.is_none());
        assert!(r.source_under.is_none());
        assert!(r.extensions.is_empty());
    }

    #[test]
    fn draft_invalid_size_rejected() {
        let d = RuleDraft {
            name: "X".into(),
            destination: "Y".into(),
            min_size: "abc".into(),
            ..Default::default()
        };
        assert!(draft_to_rule(&d).is_err());
    }

    #[test]
    fn selected_actions_filters_disabled() {
        let a = Action::Skip {
            src: PathBuf::from("a"),
            reason: "r".into(),
        };
        let b = Action::Move {
            src: PathBuf::from("b"),
            dst: PathBuf::from("c"),
            rule: "R".into(),
        };
        let rows = vec![(false, a.clone()), (true, b.clone())];
        assert_eq!(selected_actions(&rows), vec![b]);
    }
}
