mod common;

use common::{set_modified, write, FakeBin};
use organizer_core::config::{ConflictPolicy, Settings};
use organizer_core::execute::{self, Resolution};
use organizer_core::journal::{self, Journal};
use organizer_core::plan::{Action, Plan};
use organizer_core::safety::SafetyPolicy;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn policy() -> SafetyPolicy {
    SafetyPolicy::from_settings(&Settings {
        protect_system: false,
        ..Default::default()
    })
}

fn plan_with(root: &Path, actions: Vec<Action>) -> Plan {
    Plan {
        root: root.to_path_buf(),
        created_utc: "test".into(),
        conflict: ConflictPolicy::Rename,
        actions,
    }
}

fn mv(src: PathBuf, dst: PathBuf) -> Action {
    Action::Move {
        src,
        dst,
        rule: "Test".into(),
    }
}

#[test]
fn resolve_free_destination() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.txt");
    write(&src, "a");
    let dst = dir.path().join("out").join("a.txt");
    let r = execute::resolve_conflict(&src, &dst, ConflictPolicy::Rename, &HashSet::new()).unwrap();
    assert!(matches!(r, Resolution::MoveTo(p) if p == dst));
}

#[test]
fn resolve_skip_policy() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.txt");
    let dst = dir.path().join("b.txt");
    write(&src, "a");
    write(&dst, "b");
    let r = execute::resolve_conflict(&src, &dst, ConflictPolicy::Skip, &HashSet::new()).unwrap();
    assert!(matches!(r, Resolution::Skip(_)));
}

#[test]
fn resolve_rename_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.txt");
    let dst = dir.path().join("b.txt");
    write(&src, "a");
    write(&dst, "b");
    let r = execute::resolve_conflict(&src, &dst, ConflictPolicy::Rename, &HashSet::new()).unwrap();
    assert!(matches!(r, Resolution::MoveTo(p) if p == dir.path().join("b (1).txt")));
    write(&dir.path().join("b (1).txt"), "c");
    let r2 = execute::resolve_conflict(&src, &dst, ConflictPolicy::Rename, &HashSet::new()).unwrap();
    assert!(matches!(r2, Resolution::MoveTo(p) if p == dir.path().join("b (2).txt")));
}

#[test]
fn resolve_destination_is_dir() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.txt");
    write(&src, "a");
    let dst = dir.path().join("somedir");
    std::fs::create_dir(&dst).unwrap();
    let r = execute::resolve_conflict(&src, &dst, ConflictPolicy::Rename, &HashSet::new()).unwrap();
    assert!(matches!(r, Resolution::Skip(_)));
}

#[test]
fn resolve_same_file() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.txt");
    write(&src, "a");
    let r = execute::resolve_conflict(&src, &src, ConflictPolicy::Rename, &HashSet::new()).unwrap();
    assert!(matches!(r, Resolution::Skip(_)));
}

#[test]
fn resolve_overwrite_if_newer() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.txt");
    let dst = dir.path().join("b.txt");
    write(&src, "new");
    write(&dst, "old");
    let now = SystemTime::now();
    set_modified(&src, now);
    set_modified(&dst, now - Duration::from_secs(10_000));
    let r = execute::resolve_conflict(&src, &dst, ConflictPolicy::OverwriteIfNewer, &HashSet::new())
        .unwrap();
    assert!(matches!(r, Resolution::Replace { .. }));

    set_modified(&src, now - Duration::from_secs(20_000));
    let r2 = execute::resolve_conflict(&src, &dst, ConflictPolicy::OverwriteIfNewer, &HashSet::new())
        .unwrap();
    assert!(matches!(r2, Resolution::Skip(_)));

    set_modified(&src, now - Duration::from_secs(10_000));
    let r3 = execute::resolve_conflict(&src, &dst, ConflictPolicy::OverwriteIfNewer, &HashSet::new())
        .unwrap();
    assert!(matches!(r3, Resolution::Skip(_)), "equal age must not overwrite");
}

#[test]
fn resolve_claimed_collision() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.txt");
    write(&src, "a");
    let dst = dir.path().join("out").join("a.txt");
    let mut claimed = HashSet::new();
    claimed.insert(dst.clone());
    let r = execute::resolve_conflict(&src, &dst, ConflictPolicy::Rename, &claimed).unwrap();
    assert!(matches!(r, Resolution::MoveTo(p) if p == dir.path().join("out").join("a (1).txt")));
}

#[test]
fn execute_dry_run_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let s1 = root.join("src1").join("a.txt");
    let s2 = root.join("src2").join("a.txt");
    write(&s1, "one");
    write(&s2, "two");
    let dst = root.join("Dest").join("a.txt");
    let p = plan_with(root, vec![mv(s1.clone(), dst.clone()), mv(s2.clone(), dst.clone())]);
    let runs = root.join("runs");
    let mut j = Journal::create(&runs, "dry", root).unwrap();
    let report = execute::execute(&p, &policy(), &FakeBin::new(root.join("bin")), &mut j, true).unwrap();
    assert_eq!(report.moves.len(), 2);
    assert_eq!(report.moves[0].1, dst);
    assert_eq!(report.moves[1].1, root.join("Dest").join("a (1).txt"));
    assert!(s1.exists() && s2.exists());
    assert!(!root.join("Dest").exists(), "dry-run must not create directories");
}

#[test]
fn execute_apply_moves_and_journals() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = root.join("a.txt");
    write(&src, "content");
    let dst = root.join("Dest").join("a.txt");
    let p = plan_with(root, vec![mv(src.clone(), dst.clone())]);
    let mut j = Journal::create(&root.join("runs"), "run-1", root).unwrap();
    let report = execute::execute(&p, &policy(), &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    assert_eq!(report.moves.len(), 1);
    assert!(dst.exists());
    assert!(!src.exists());
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "content");
    let records = journal::read_records(&j.path).unwrap();
    let ops: Vec<&str> = records.iter().map(|r| r.op.as_str()).collect();
    assert!(ops.contains(&"run_start"));
    assert!(ops.contains(&"move"));
    assert!(ops.contains(&"run_end"));
}

#[test]
fn execute_overwrite_recycles_old_destination() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = root.join("a.txt");
    let dst = root.join("Dest").join("a.txt");
    write(&src, "new content");
    write(&dst, "old content");
    let now = SystemTime::now();
    set_modified(&src, now);
    set_modified(&dst, now - Duration::from_secs(10_000));
    let mut p = plan_with(root, vec![mv(src.clone(), dst.clone())]);
    p.conflict = ConflictPolicy::OverwriteIfNewer;
    let bin = FakeBin::new(root.join("bin"));
    let mut j = Journal::create(&root.join("runs"), "run-ow", root).unwrap();
    execute::execute(&p, &policy(), &bin, &mut j, false).unwrap();
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "new content");
    assert_eq!(bin.names(), vec!["a.txt".to_string()]);
    assert_eq!(
        std::fs::read_to_string(bin.dir.join("a.txt")).unwrap(),
        "old content"
    );
    let records = journal::read_records(&j.path).unwrap();
    assert!(records.iter().any(|r| r.op == "recycle" && r.status == "done"));
}

#[test]
fn execute_missing_source_skips() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let p = plan_with(
        root,
        vec![mv(root.join("ghost.txt"), root.join("Dest").join("ghost.txt"))],
    );
    let mut j = Journal::create(&root.join("runs"), "run-ghost", root).unwrap();
    let report = execute::execute(&p, &policy(), &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    assert_eq!(report.moves.len(), 0);
    assert_eq!(report.skipped.len(), 1);
}

#[test]
fn execute_protected_destination_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let protected = root.join("Protected");
    std::fs::create_dir(&protected).unwrap();
    let src = root.join("a.txt");
    write(&src, "a");
    let dst = protected.join("a.txt");
    let p = plan_with(root, vec![mv(src.clone(), dst.clone())]);
    let pol = SafetyPolicy::from_settings(&Settings {
        protect_system: false,
        extra_protected: vec![protected.clone()],
        ..Default::default()
    });
    let mut j = Journal::create(&root.join("runs"), "run-prot", root).unwrap();
    let report = execute::execute(&p, &pol, &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    assert_eq!(report.moves.len(), 0);
    assert!(src.exists());
    assert!(!dst.exists());
}
