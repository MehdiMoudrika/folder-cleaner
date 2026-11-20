use crate::config::ConflictPolicy;
use crate::execute::{perform_move, resolve_conflict, Resolution};
use crate::journal::{read_records, Journal, OpRecord};
use crate::safety::SafetyPolicy;
use crate::{Error, Result};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct UndoReport {
    pub dry_run: bool,
    /// (current location, restored location) pairs.
    pub reversed: Vec<(PathBuf, PathBuf)>,
    /// Recycled files: no reliable programmatic Recycle Bin restore exists,
    /// so these are listed for manual restore from the bin.
    pub manual_restore: Vec<PathBuf>,
    pub skipped: Vec<(PathBuf, String)>,
    pub errors: Vec<(PathBuf, String)>,
}

/// Reverse a run: moves go back (rename-back on conflict, never overwrite),
/// recycled files are listed for manual restore. Refuses to undo twice.
pub fn undo(journal_path: &Path, policy: &SafetyPolicy, dry_run: bool) -> Result<UndoReport> {
    let records = read_records(journal_path)?;
    if records.iter().any(|r| r.op == "undo_end") {
        return Err(Error::Journal(format!(
            "run {} was already undone",
            journal_path.display()
        )));
    }
    let mut report = UndoReport {
        dry_run,
        ..Default::default()
    };
    let ops: Vec<&OpRecord> = records
        .iter()
        .filter(|r| r.status == "done" && (r.op == "move" || r.op == "recycle"))
        .collect();

    let mut journal = if dry_run {
        None
    } else {
        Some(Journal::append(journal_path)?)
    };
    if let Some(j) = &mut journal {
        j.push(OpRecord::info("undo_start", ""))?;
    }

    let mut claimed: HashSet<PathBuf> = HashSet::new();
    for rec in ops.iter().rev() {
        match rec.op.as_str() {
            "recycle" => {
                if let Some(p) = &rec.path {
                    report.manual_restore.push(p.clone());
                }
            }
            "move" => {
                let (Some(from), Some(to)) = (&rec.dst, &rec.src) else {
                    continue;
                };
                if fs::symlink_metadata(from).is_err() {
                    report.skipped.push((
                        from.clone(),
                        "file no longer at destination; nothing to reverse".into(),
                    ));
                    continue;
                }
                if policy.is_protected(from) || policy.is_protected(to) {
                    report
                        .skipped
                        .push((from.clone(), "protected path".into()));
                    continue;
                }
                let resolution = resolve_conflict(from, to, ConflictPolicy::Rename, &claimed)?;
                let final_to = match resolution {
                    Resolution::MoveTo(p) => p,
                    Resolution::Skip(reason) => {
                        report.skipped.push((from.clone(), reason));
                        continue;
                    }
                    Resolution::Replace { .. } => {
                        report
                            .skipped
                            .push((from.clone(), "undo never overwrites".into()));
                        continue;
                    }
                };
                claimed.insert(final_to.clone());
                if dry_run {
                    report.reversed.push((from.clone(), final_to));
                    continue;
                }
                if let Some(parent) = final_to.parent() {
                    if let Err(e) = fs::create_dir_all(parent) {
                        report
                            .errors
                            .push((from.clone(), format!("create dir: {e}")));
                        continue;
                    }
                }
                match perform_move(from, &final_to, journal.as_mut().unwrap(), "undo_move", None)
                {
                    Ok(()) => report.reversed.push((from.clone(), final_to)),
                    Err(e) => report.errors.push((from.clone(), e.to_string())),
                }
            }
            _ => {}
        }
    }
    if let Some(j) = &mut journal {
        // A partially failed undo must stay retryable: History and analytics
        // treat undo_end as the run being fully reversed, so only close the
        // undo when every reverse attempt succeeded.
        if report.errors.is_empty() {
            j.push(OpRecord::new("undo_end", "done"))?;
        }
    }
    Ok(report)
}
