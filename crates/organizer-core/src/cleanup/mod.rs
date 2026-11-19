//! Suggest-only cleanup analysis. Nothing here deletes anything; suggestions
//! become `Action::Delete` entries in a Plan that the user edits and confirms.

pub mod duplicates;
pub mod junk;
pub mod stale;

use crate::config::CleanupSettings;
use crate::safety::SafetyPolicy;
use crate::scan::ScanResult;
use crate::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionKind {
    Duplicate,
    ZeroByte,
    TempLeftover,
    EmptyFolder,
    LargeCold,
    OldInstaller,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub path: PathBuf,
    pub kind: SuggestionKind,
    pub reason: String,
    /// Reclaimable bytes if this suggestion is acted on.
    pub size: u64,
    pub last_access: Option<SystemTime>,
    pub last_modified: Option<SystemTime>,
    pub confidence: Confidence,
    /// Duplicate group id (full blake3 hex), if applicable.
    pub group: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CleanupReport {
    pub suggestions: Vec<Suggestion>,
    pub potential_savings: u64,
    pub scanned_files: usize,
    pub notes: Vec<String>,
}

/// Analyze a scan snapshot plus the folder tree (for empty folders).
/// The snapshot must come from `scan::scan` so protected/cloud/reparse
/// entries are already excluded.
pub fn suggest(
    root: &Path,
    policy: &SafetyPolicy,
    settings: &CleanupSettings,
    scanned: &ScanResult,
    exclude_globs: &[String],
    exclude_paths: &[PathBuf],
) -> Result<CleanupReport> {
    let mut notes = Vec::new();
    let mut suggestions = Vec::new();
    suggestions.extend(duplicates::find(scanned, settings, &mut notes)?);
    suggestions.extend(junk::file_suggestions(scanned));
    suggestions.extend(junk::empty_folders(
        root,
        policy,
        exclude_globs,
        exclude_paths,
    )?);
    suggestions.extend(stale::large_cold(scanned, settings, &mut notes));
    suggestions.extend(stale::old_installers(scanned, settings));

    suggestions.sort_by(|a, b| {
        kind_order(a.kind)
            .cmp(&kind_order(b.kind))
            .then_with(|| {
                // Empty folders: deepest first, so children are recycled
                // before their parents (both in preview and in apply).
                if a.kind == SuggestionKind::EmptyFolder && b.kind == SuggestionKind::EmptyFolder {
                    b.path
                        .components()
                        .count()
                        .cmp(&a.path.components().count())
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then(b.size.cmp(&a.size))
            .then(a.path.cmp(&b.path))
    });
    let potential_savings = suggestions.iter().map(|s| s.size).sum();
    Ok(CleanupReport {
        suggestions,
        potential_savings,
        scanned_files: scanned.files.len(),
        notes,
    })
}

fn kind_order(k: SuggestionKind) -> u8 {
    match k {
        SuggestionKind::Duplicate => 0,
        SuggestionKind::TempLeftover => 1,
        SuggestionKind::ZeroByte => 2,
        SuggestionKind::EmptyFolder => 3,
        SuggestionKind::OldInstaller => 4,
        SuggestionKind::LargeCold => 5,
    }
}
