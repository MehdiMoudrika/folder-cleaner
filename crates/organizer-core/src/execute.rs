use crate::config::ConflictPolicy;
use crate::journal::{Journal, OpRecord};
use crate::plan::{Action, Plan};
use crate::safety::{self, SafetyPolicy};
use crate::{Error, Result};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Recycle Bin abstraction so tests never touch the real bin.
pub trait Recycle {
    fn send_to_bin(&self, path: &Path) -> Result<()>;
}

pub struct WindowsBin;

impl Recycle for WindowsBin {
    fn send_to_bin(&self, path: &Path) -> Result<()> {
        trash::delete(path)
            .map_err(|e| Error::Other(format!("recycle bin failed for {}: {e}", path.display())))
    }
}

#[derive(Debug, Clone)]
pub enum Resolution {
    MoveTo(PathBuf),
    Skip(String),
    /// Source is strictly newer: recycle the existing destination first.
    Replace {
        final_dst: PathBuf,
        recycle_existing: PathBuf,
    },
}

fn exists_no_follow(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// Resolve a destination conflict. `claimed` holds destinations already
/// assigned earlier in this run, so dry-run previews match real execution
/// even when two actions target the same name.
pub fn resolve_conflict(
    src: &Path,
    dst: &Path,
    policy: ConflictPolicy,
    claimed: &HashSet<PathBuf>,
) -> Result<Resolution> {
    let occupied = exists_no_follow(dst) || claimed.contains(dst);
    if !occupied {
        return Ok(Resolution::MoveTo(dst.to_path_buf()));
    }
    if dst.is_dir() {
        return Ok(Resolution::Skip("destination is a directory".into()));
    }
    if safety::canonical_lossy(src) == safety::canonical_lossy(dst) {
        return Ok(Resolution::Skip(
            "source and destination are the same file".into(),
        ));
    }
    match policy {
        ConflictPolicy::Skip => Ok(Resolution::Skip("destination exists (policy: skip)".into())),
        ConflictPolicy::Rename => {
            let parent = dst.parent().unwrap_or(Path::new(".")).to_path_buf();
            let stem = dst
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("file")
                .to_string();
            let ext = dst
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string());
            for n in 1..=1000u32 {
                let name = match &ext {
                    Some(e) => format!("{stem} ({n}).{e}"),
                    None => format!("{stem} ({n})"),
                };
                let cand = parent.join(name);
                if !exists_no_follow(&cand) && !claimed.contains(&cand) {
                    return Ok(Resolution::MoveTo(cand));
                }
            }
            Ok(Resolution::Skip("too many name conflicts (1000)".into()))
        }
        ConflictPolicy::OverwriteIfNewer => {
            let sm = fs::metadata(src)
                .map_err(|e| crate::error::io(src, e))?
                .modified()
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let dm = fs::metadata(dst)
                .map_err(|e| crate::error::io(dst, e))?
                .modified()
                .unwrap_or(SystemTime::UNIX_EPOCH);
            if sm > dm {
                Ok(Resolution::Replace {
                    final_dst: dst.to_path_buf(),
                    recycle_existing: dst.to_path_buf(),
                })
            } else {
                Ok(Resolution::Skip(
                    "existing destination is newer or same age".into(),
                ))
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct RunReport {
    pub dry_run: bool,
    /// (source, final destination) pairs; intended in dry-run, performed otherwise.
    pub moves: Vec<(PathBuf, PathBuf)>,
    pub skipped: Vec<(PathBuf, String)>,
    pub errors: Vec<(PathBuf, String)>,
    pub recycled: Vec<PathBuf>,
    pub bytes: u64,
}

/// Execute a plan. Every action is re-validated against the live filesystem:
/// the plan is a proposal, not a trust boundary. Errors on individual files
/// are reported and the run continues; nothing panics.
pub fn execute(
    plan: &Plan,
    policy: &SafetyPolicy,
    bin: &dyn Recycle,
    journal: &mut Journal,
    dry_run: bool,
) -> Result<RunReport> {
    execute_with_progress(plan, policy, bin, journal, dry_run, &mut |_, _| {})
}

/// Same as [`execute`], calling `progress(done, total)` after each plan
/// action so a UI can show a real bar. Keep the callback cheap.
pub fn execute_with_progress(
    plan: &Plan,
    policy: &SafetyPolicy,
    bin: &dyn Recycle,
    journal: &mut Journal,
    dry_run: bool,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<RunReport> {
    let mut report = RunReport {
        dry_run,
        ..Default::default()
    };
    let mut claimed: HashSet<PathBuf> = HashSet::new();
    // Paths already (or virtually, in dry-run) recycled this run, so nested
    // empty-folder previews match what apply will actually do.
    let mut removed: HashSet<PathBuf> = HashSet::new();
    let total = plan.actions.len();
    let root = safety::canonical_lossy(&plan.root);

    for (index, action) in plan.actions.iter().enumerate() {
        // Execute is a trust boundary: a crafted plan must never reach outside
        // its own root. Destinations may be absolute by design; sources and
        // cleanup targets may not.
        let source = match action {
            Action::Move { src, .. } => Some(src),
            Action::Delete { path, .. } => Some(path),
            Action::Skip { .. } => None,
        };
        if let Some(path) = source {
            if !safety::path_starts_with(&safety::canonical_lossy(path), &root) {
                report.errors.push((
                    path.clone(),
                    "path is outside the scan root".to_string(),
                ));
                progress(index + 1, total);
                continue;
            }
            if matches!(action, Action::Delete { .. })
                && safety::path_eq(&safety::canonical_lossy(path), &root)
            {
                report.errors.push((
                    path.clone(),
                    "refusing to delete the scan root".to_string(),
                ));
                progress(index + 1, total);
                continue;
            }
        }

        run_action(
            action,
            plan.conflict,
            policy,
            bin,
            journal,
            dry_run,
            &mut report,
            &mut claimed,
            &mut removed,
        )?;
        progress(index + 1, total);
    }

    let status = if dry_run {
        "dry_run"
    } else if report.errors.is_empty() {
        "completed"
    } else {
        "completed_with_errors"
    };
    journal.finish(status)?;
    Ok(report)
}

/// One plan action, re-validated. Extracted so the loop above can report
/// progress exactly once per action, including skips and failures.
#[allow(clippy::too_many_arguments)]
fn run_action(
    action: &Action,
    conflict: ConflictPolicy,
    policy: &SafetyPolicy,
    bin: &dyn Recycle,
    journal: &mut Journal,
    dry_run: bool,
    report: &mut RunReport,
    claimed: &mut HashSet<PathBuf>,
    removed: &mut HashSet<PathBuf>,
) -> Result<()> {
    let (src, dst, rule) = match action {
        Action::Move { src, dst, rule } => (src, dst, rule.as_str()),
        Action::Skip { src, reason } => {
            report.skipped.push((src.clone(), reason.clone()));
            return Ok(());
        }
        Action::Delete { path, reason, kind } => {
            handle_delete(
                path, reason, kind, policy, bin, journal, dry_run, report, removed,
            );
            return Ok(());
        }
    };

    let md = match fs::symlink_metadata(src) {
        Ok(m) => m,
        Err(_) => {
            report
                .skipped
                .push((src.clone(), "source vanished before execute".into()));
            return Ok(());
        }
    };
    if !md.is_file() {
        report
            .skipped
            .push((src.clone(), "source is not a regular file".into()));
        return Ok(());
    }
    let attrs = crate::scan::attributes(&md);
    if safety::is_reparse(attrs) {
        report
            .skipped
            .push((src.clone(), "source became a reparse point".into()));
        return Ok(());
    }
    if safety::is_cloud(attrs) {
        report
            .skipped
            .push((src.clone(), "cloud placeholder (never opened)".into()));
        return Ok(());
    }
    if policy.is_protected(src) {
        report
            .skipped
            .push((src.clone(), "source is protected".into()));
        return Ok(());
    }
    if policy.is_protected(dst) {
        report.skipped.push((
            src.clone(),
            format!("destination {} is protected", dst.display()),
        ));
        return Ok(());
    }

    let resolution = match resolve_conflict(src, dst, conflict, claimed) {
        Ok(r) => r,
        Err(e) => {
            report.errors.push((src.clone(), e.to_string()));
            return Ok(());
        }
    };
    let final_dst = match resolution {
        Resolution::MoveTo(p) => p,
        Resolution::Skip(reason) => {
            report.skipped.push((src.clone(), reason));
            return Ok(());
        }
        Resolution::Replace {
            final_dst,
            recycle_existing,
        } => {
            if dry_run {
                final_dst
            } else {
                // Capture the size before the Recycle Bin takes the file: the
                // path is gone afterwards, so a later metadata call would
                // journal a missing size forever.
                let recycled_size = fs::symlink_metadata(&recycle_existing)
                    .ok()
                    .map(|m| m.len());
                if let Err(e) = bin.send_to_bin(&recycle_existing) {
                    report.errors.push((
                        src.clone(),
                        format!("could not recycle existing destination: {e}"),
                    ));
                    return Ok(());
                }
                let mut rec = OpRecord::recycle(&recycle_existing);
                rec.size = recycled_size;
                journal.push(rec)?;
                report.recycled.push(recycle_existing);
                final_dst
            }
        }
    };
    claimed.insert(final_dst.clone());

    if dry_run {
        report.moves.push((src.clone(), final_dst));
        report.bytes += md.len();
        return Ok(());
    }

    if let Some(parent) = final_dst.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            report
                .errors
                .push((src.clone(), format!("create destination dir: {e}")));
            return Ok(());
        }
    }
    match perform_move(src, &final_dst, journal, "move", Some(rule)) {
        Ok(()) => {
            report.moves.push((src.clone(), final_dst));
            report.bytes += md.len();
        }
        Err(e) => report.errors.push((src.clone(), e.to_string())),
    }
    Ok(())
}

/// Cleanup deletion: Recycle Bin only, with full run-time re-validation.
/// Folders must still be empty at execute time (TOCTOU re-check).
fn handle_delete(
    path: &Path,
    reason: &str,
    kind: &str,
    policy: &SafetyPolicy,
    bin: &dyn Recycle,
    journal: &mut Journal,
    dry_run: bool,
    report: &mut RunReport,
    removed: &mut HashSet<PathBuf>,
) {
    let md = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => {
            report
                .skipped
                .push((path.to_path_buf(), "target vanished before execute".into()));
            return;
        }
    };
    let attrs = crate::scan::attributes(&md);
    if safety::is_reparse(attrs) {
        report
            .skipped
            .push((path.to_path_buf(), "reparse point never deleted".into()));
        return;
    }
    if safety::is_cloud(attrs) {
        report
            .skipped
            .push((path.to_path_buf(), "cloud placeholder never deleted".into()));
        return;
    }
    if policy.is_protected(path) {
        report
            .skipped
            .push((path.to_path_buf(), "protected path".into()));
        return;
    }
    if md.is_dir() {
        // Empty means: no children, or only children already (or virtually)
        // recycled earlier in this run.
        let still_empty = fs::read_dir(safety::long_path(path))
            .map(|rd| {
                rd.flatten().all(|child| {
                    let cp = dunce::simplified(&child.path()).to_path_buf();
                    removed.contains(&cp)
                })
            })
            .unwrap_or(false);
        if !still_empty {
            report
                .skipped
                .push((path.to_path_buf(), "folder is no longer empty".into()));
            return;
        }
    } else if !md.is_file() {
        report
            .skipped
            .push((path.to_path_buf(), "not a regular file or folder".into()));
        return;
    }
    if dry_run {
        report.recycled.push(path.to_path_buf());
        removed.insert(path.to_path_buf());
        return;
    }
    match bin.send_to_bin(path) {
        Ok(()) => {
            let mut rec = OpRecord::recycle(path);
            rec.detail = Some(format!("{kind}: {reason}"));
            rec.size = md.is_file().then(|| md.len());
            if let Err(e) = journal.push(rec) {
                report.errors.push((path.to_path_buf(), e.to_string()));
                return;
            }
            report.recycled.push(path.to_path_buf());
            removed.insert(path.to_path_buf());
        }
        Err(e) => report.errors.push((path.to_path_buf(), e.to_string())),
    }
}

/// Same-volume rename; on ERROR_NOT_SAME_DEVICE fall back to
/// copy -> blake3 verify -> atomic-ish rename -> delete source.
/// If the source cannot be deleted afterwards, the new copy is removed so
/// the filesystem is left exactly as it was.
pub fn perform_move(
    src: &Path,
    dst: &Path,
    journal: &mut Journal,
    op: &str,
    rule: Option<&str>,
) -> Result<()> {
    let size = fs::metadata(src).ok().map(|m| m.len());
    let s = safety::long_path(src);
    let d = safety::long_path(dst);
    match fs::rename(&s, &d) {
        Ok(()) => {
            journal.push(move_record(op, src, dst, rule, None, size))?;
            Ok(())
        }
        Err(e)
            if e.kind() == std::io::ErrorKind::CrossesDevices || e.raw_os_error() == Some(17) =>
        {
            copy_verify_delete(src, dst, &s, &d, journal, op, rule, size)
        }
        Err(e) => Err(crate::error::io(src, e)),
    }
}

fn move_record(
    op: &str,
    src: &Path,
    dst: &Path,
    rule: Option<&str>,
    detail: Option<&str>,
    size: Option<u64>,
) -> OpRecord {
    let mut rec = OpRecord::new(op, "done");
    rec.src = Some(src.to_path_buf());
    rec.dst = Some(dst.to_path_buf());
    rec.rule = rule.map(|r| r.to_string());
    rec.detail = detail.map(|d| d.to_string());
    rec.size = size;
    rec
}

fn copy_verify_delete(
    src: &Path,
    dst: &Path,
    s: &Path,
    d: &Path,
    journal: &mut Journal,
    op: &str,
    rule: Option<&str>,
    size: Option<u64>,
) -> Result<()> {
    let file_name = dst.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let mut tmp = dst.with_file_name(format!("{file_name}.organizer-part"));
    let mut n = 1;
    while exists_no_follow(&tmp) {
        tmp = dst.with_file_name(format!("{file_name}.organizer-part-{n}"));
        n += 1;
    }
    let t = safety::long_path(&tmp);
    fs::copy(s, &t).map_err(|e| crate::error::io(src, e))?;

    let verified = hash_file(s).and_then(|a| hash_file(&t).map(|b| a == b));
    match verified {
        Ok(true) => {}
        Ok(false) => {
            let _ = fs::remove_file(&t);
            return Err(Error::Other(format!(
                "copy verification failed for {}",
                src.display()
            )));
        }
        Err(e) => {
            let _ = fs::remove_file(&t);
            return Err(e);
        }
    }
    fs::rename(&t, d).map_err(|e| crate::error::io(&tmp, e))?;
    if let Err(e) = fs::remove_file(s) {
        let _ = fs::remove_file(d);
        return Err(Error::Other(format!(
            "copied to {} but could not delete source {}: {e}",
            dst.display(),
            src.display()
        )));
    }
    journal.push(move_record(
        op,
        src,
        dst,
        rule,
        Some("cross-volume copy+verify"),
        size,
    ))?;
    Ok(())
}

pub(crate) fn hash_file(p: &Path) -> Result<blake3::Hash> {
    let mut f = fs::File::open(p).map_err(|e| crate::error::io(p, e))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|e| crate::error::io(p, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize())
}
