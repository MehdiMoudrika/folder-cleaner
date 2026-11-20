use super::{Confidence, Suggestion, SuggestionKind};
use crate::safety::{self, SafetyPolicy};
use crate::scan::{ScanResult, ScannedFile};
use crate::{Error, Result};
use globset::{Glob, GlobSetBuilder};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Zero-byte files and temp/leftover patterns from the scan snapshot.
pub fn file_suggestions(scanned: &ScanResult) -> Vec<Suggestion> {
    let mut out = Vec::new();
    for f in &scanned.files {
        let name = f.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let lower = name.to_ascii_lowercase();
        if f.size == 0 {
            out.push(base(f, SuggestionKind::ZeroByte, "zero-byte file".into(), Confidence::Medium));
            continue;
        }
        let is_temp = lower.ends_with(".tmp")
            || lower.ends_with(".bak")
            || lower.ends_with(".old")
            || lower.ends_with(".partial")
            || lower.ends_with(".crdownload")
            || lower.ends_with(".opdownload")
            || lower.ends_with(".download")
            || lower.contains(".organizer-part")
            || name.starts_with("~$");
        if is_temp {
            let confidence = if name.starts_with("~$")
                || lower.ends_with(".crdownload")
                || lower.contains(".organizer-part")
            {
                Confidence::High
            } else {
                Confidence::Medium
            };
            out.push(base(
                f,
                SuggestionKind::TempLeftover,
                format!("temp/leftover pattern: {name}"),
                confidence,
            ));
        }
    }
    out
}

fn base(f: &ScannedFile, kind: SuggestionKind, reason: String, confidence: Confidence) -> Suggestion {
    Suggestion {
        path: f.path.clone(),
        kind,
        reason,
        size: f.size,
        last_access: f.accessed,
        last_modified: Some(f.modified),
        confidence,
        group: None,
    }
}

/// Empty folders, contents-first so nested empties collapse (a parent whose
/// only children are suggested-empty folders is itself suggested). The scan
/// root is never suggested. Folders containing reparse points, cloud dirs,
/// protected/hidden/system/excluded entries are conservatively NOT suggested.
pub fn empty_folders(
    root: &Path,
    policy: &SafetyPolicy,
    exclude_globs: &[String],
    exclude_paths: &[PathBuf],
) -> Result<Vec<Suggestion>> {
    let mut builder = GlobSetBuilder::new();
    for g in exclude_globs {
        builder.add(
            Glob::new(g).map_err(|e| Error::Config(format!("bad exclude glob '{g}': {e}")))?,
        );
    }
    let excludes = builder.build().map_err(|e| Error::Config(e.to_string()))?;
    let exclude_paths: Vec<PathBuf> = exclude_paths
        .iter()
        .map(|p| safety::canonical_lossy(p))
        .collect();

    let mut out = Vec::new();
    let mut non_empty: HashSet<PathBuf> = HashSet::new();
    // Paths pruned before traversal. RefCell because filter_entry borrows its
    // closure for the whole walk.
    let pruned: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());

    let walker = WalkDir::new(safety::long_path(root))
        .contents_first(true)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let p = dunce::simplified(e.path()).to_path_buf();
            let attrs = e.metadata().map(|m| crate::scan::attributes(&m)).unwrap_or(0);
            let name = e.file_name().to_string_lossy();
            let disqualified = safety::is_reparse(attrs)
                || safety::is_cloud(attrs)
                || policy.is_protected(&p)
                || (!policy.include_hidden && attrs & safety::FILE_ATTRIBUTE_HIDDEN != 0)
                || (!policy.include_system && attrs & safety::FILE_ATTRIBUTE_SYSTEM != 0)
                || excludes.is_match(name.as_ref())
                || exclude_paths
                    .iter()
                    .any(|x| safety::path_starts_with(&p, x));
            if disqualified {
                // Never descend, but mark it so its parents are not mistaken
                // for empty just because the subtree was pruned.
                pruned.borrow_mut().insert(p);
                return false;
            }
            true
        });

    for entry in walker {
        let e = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        if e.depth() == 0 || !e.file_type().is_dir() {
            continue;
        }
        let p = dunce::simplified(e.path()).to_path_buf();
        let attrs = e.metadata().map(|m| crate::scan::attributes(&m)).unwrap_or(0);
        let name = e.file_name().to_string_lossy();
        let disqualified = safety::is_reparse(attrs)
            || safety::is_cloud(attrs)
            || policy.is_protected(&p)
            || (!policy.include_hidden && attrs & safety::FILE_ATTRIBUTE_HIDDEN != 0)
            || (!policy.include_system && attrs & safety::FILE_ATTRIBUTE_SYSTEM != 0)
            || excludes.is_match(name.as_ref())
            || exclude_paths
                .iter()
                .any(|x| safety::path_starts_with(&p, x));
        if disqualified {
            non_empty.insert(p);
            continue;
        }

        let mut empty = true;
        match std::fs::read_dir(safety::long_path(&p)) {
            Ok(rd) => {
                for child in rd.flatten() {
                    let cmd = match child.metadata() {
                        Ok(m) => m,
                        Err(_) => {
                            empty = false;
                            break;
                        }
                    };
                    let cattrs = crate::scan::attributes(&cmd);
                    if cmd.is_file() || safety::is_reparse(cattrs) || cmd.is_symlink() {
                        empty = false;
                        break;
                    }
                    if cmd.is_dir() {
                        let cs = dunce::simplified(&child.path()).to_path_buf();
                        if non_empty.contains(&cs) || pruned.borrow().contains(&cs) {
                            empty = false;
                            break;
                        }
                    } else {
                        empty = false;
                        break;
                    }
                }
            }
            Err(_) => empty = false,
        }

        if empty {
            out.push(Suggestion {
                path: p,
                kind: SuggestionKind::EmptyFolder,
                reason: "empty folder (nested empty parents also listed)".into(),
                size: 0,
                last_access: None,
                last_modified: None,
                confidence: Confidence::High,
                group: None,
            });
        } else {
            non_empty.insert(p);
        }
    }
    Ok(out)
}
