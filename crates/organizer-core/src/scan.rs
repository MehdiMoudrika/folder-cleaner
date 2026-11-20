use crate::safety::{self, SafetyPolicy};
use crate::{Error, Result};
use globset::{Glob, GlobSetBuilder};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct ScannedFile {
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
    pub created: Option<SystemTime>,
    /// May be unreliable on Windows: NTFS last-access updates are often
    /// disabled system-wide. Cleanup suggestions label this caveat.
    pub accessed: Option<SystemTime>,
    /// Windows FILE_ATTRIBUTE_* bits (0 on other platforms).
    pub attrs: u32,
}

#[derive(Debug, Clone)]
pub struct Skipped {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct ScanResult {
    pub files: Vec<ScannedFile>,
    pub skipped: Vec<Skipped>,
    pub errors: Vec<Skipped>,
}

#[cfg(windows)]
pub(crate) fn attributes(md: &std::fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    md.file_attributes()
}

#[cfg(not(windows))]
pub(crate) fn attributes(_: &std::fs::Metadata) -> u32 {
    0
}

/// Snapshot a folder tree. Metadata only: cloud placeholders are never
/// opened, reparse points are never descended, protected subtrees are pruned.
pub fn scan(
    root: &Path,
    policy: &SafetyPolicy,
    exclude_globs: &[String],
    exclude_paths: &[PathBuf],
) -> Result<ScanResult> {
    if policy.is_protected(root) {
        return Err(Error::Protected(root.to_path_buf()));
    }
    let md = std::fs::metadata(root).map_err(|e| crate::error::io(root, e))?;
    if !md.is_dir() {
        return Err(Error::Other(format!(
            "{} is not a directory",
            root.display()
        )));
    }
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

    let mut result = ScanResult::default();
    let mut pruned: Vec<Skipped> = Vec::new();

    let walker = WalkDir::new(safety::long_path(root)).follow_links(false);
    let mut it = walker.into_iter().filter_entry(|e| {
        if e.depth() == 0 {
            return true;
        }
        let p = e.path();
        let attrs = e.metadata().map(|m| attributes(&m)).unwrap_or(0);
        if e.file_type().is_symlink() || safety::is_reparse(attrs) {
            pruned.push(Skipped {
                path: p.to_path_buf(),
                reason: "reparse point (junction/symlink) skipped".into(),
            });
            return false;
        }
        if policy.is_protected(p) {
            pruned.push(Skipped {
                path: p.to_path_buf(),
                reason: "protected path".into(),
            });
            return false;
        }
        if exclude_paths
            .iter()
            .any(|x| safety::path_starts_with(&p, x))
        {
            pruned.push(Skipped {
                path: p.to_path_buf(),
                reason: "excluded path".into(),
            });
            return false;
        }
        if excludes.is_match(e.file_name().to_string_lossy().as_ref()) {
            pruned.push(Skipped {
                path: p.to_path_buf(),
                reason: "excluded by glob".into(),
            });
            return false;
        }
        if e.file_type().is_dir() {
            if !policy.include_hidden && attrs & safety::FILE_ATTRIBUTE_HIDDEN != 0 {
                pruned.push(Skipped {
                    path: p.to_path_buf(),
                    reason: "hidden directory".into(),
                });
                return false;
            }
            if !policy.include_system && attrs & safety::FILE_ATTRIBUTE_SYSTEM != 0 {
                pruned.push(Skipped {
                    path: p.to_path_buf(),
                    reason: "system directory".into(),
                });
                return false;
            }
        }
        true
    });

    while let Some(entry) = it.next() {
        match entry {
            Err(e) => {
                result.errors.push(Skipped {
                    path: e
                        .path()
                        .map(|p| p.to_path_buf())
                        .unwrap_or_else(|| root.to_path_buf()),
                    reason: e.to_string(),
                });
            }
            Ok(e) => {
                if e.depth() == 0 || !e.file_type().is_file() {
                    continue;
                }
                let p = dunce::simplified(e.path()).to_path_buf();
                let name = e.file_name().to_string_lossy().into_owned();
                let md = match e.metadata() {
                    Ok(m) => m,
                    Err(err) => {
                        result.errors.push(Skipped {
                            path: p,
                            reason: err.to_string(),
                        });
                        continue;
                    }
                };
                let attrs = attributes(&md);
                let skip = |reason: &str| Skipped {
                    path: p.clone(),
                    reason: reason.into(),
                };
                if safety::is_reparse(attrs) {
                    result.skipped.push(skip("reparse point (junction/symlink) skipped"));
                    continue;
                }
                if safety::is_cloud(attrs) {
                    result.skipped.push(skip("cloud placeholder (never opened)"));
                    continue;
                }
                if !policy.include_hidden && attrs & safety::FILE_ATTRIBUTE_HIDDEN != 0 {
                    result.skipped.push(skip("hidden file"));
                    continue;
                }
                if !policy.include_system && attrs & safety::FILE_ATTRIBUTE_SYSTEM != 0 {
                    result.skipped.push(skip("system file"));
                    continue;
                }
                if safety::is_reserved_name(&name) {
                    result.skipped.push(skip("reserved device name"));
                    continue;
                }
                if excludes.is_match(&name) {
                    result.skipped.push(skip("excluded by glob"));
                    continue;
                }
                if policy.is_protected(&p) {
                    result.skipped.push(skip("protected path"));
                    continue;
                }
                if exclude_paths
                    .iter()
                    .any(|x| safety::path_starts_with(&p, x))
                {
                    result.skipped.push(skip("excluded path"));
                    continue;
                }
                result.files.push(ScannedFile {
                    path: p,
                    size: md.len(),
                    modified: md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    created: md.created().ok(),
                    accessed: md.accessed().ok(),
                    attrs,
                });
            }
        }
    }
    result.skipped.extend(pruned);
    Ok(result)
}
