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
    let recycle = records
        .iter()
        .find(|r| r.op == "recycle" && r.status == "done")
        .expect("recycle record");
    assert_eq!(
        recycle.size,
        Some("old content".len() as u64),
        "the recycled destination size must be journaled before the bin takes the file"
    );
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
fn execute_refuses_move_source_outside_root() {
    let root_dir = tempfile::tempdir().unwrap();
    let outside_dir = tempfile::tempdir().unwrap();
    let root = root_dir.path();
    let outside = outside_dir.path().join("outside.txt");
    write(&outside, "outside");
    let p = plan_with(
        root,
        vec![mv(outside.clone(), root.join("Dest").join("outside.txt"))],
    );
    let mut j = Journal::create(&root.join("runs"), "run-out-move", root).unwrap();
    let report = execute::execute(&p, &policy(), &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    assert_eq!(report.moves.len(), 0);
    assert!(!report.errors.is_empty(), "out-of-root move must be refused");
    assert!(outside.exists(), "outside source must be untouched");
}

#[test]
fn execute_refuses_delete_outside_root() {
    let root_dir = tempfile::tempdir().unwrap();
    let outside_dir = tempfile::tempdir().unwrap();
    let root = root_dir.path();
    let outside = outside_dir.path().join("outside.txt");
    write(&outside, "outside");
    let p = plan_with(
        root,
        vec![Action::Delete {
            path: outside.clone(),
            reason: "test".into(),
            kind: "test".into(),
        }],
    );
    let bin = FakeBin::new(root.join("bin"));
    let mut j = Journal::create(&root.join("runs"), "run-out-delete", root).unwrap();
    let report = execute::execute(&p, &policy(), &bin, &mut j, false).unwrap();
    assert_eq!(report.recycled.len(), 0);
    assert!(!report.errors.is_empty(), "out-of-root delete must be refused");
    assert!(outside.exists(), "outside file must be untouched");
    assert!(bin.names().is_empty());
}

#[test]
fn execute_refuses_to_delete_scan_root() {
    let root_dir = tempfile::tempdir().unwrap();
    let root = root_dir.path();
    let p = plan_with(
        root,
        vec![Action::Delete {
            path: root.to_path_buf(),
            reason: "test".into(),
            kind: "test".into(),
        }],
    );
    let bin = FakeBin::new(root.join("bin"));
    let mut j = Journal::create(&root.join("runs"), "run-root-delete", root).unwrap();
    let report = execute::execute(&p, &policy(), &bin, &mut j, false).unwrap();
    assert_eq!(report.recycled.len(), 0);
    assert!(!report.errors.is_empty(), "the scan root must never be deleted");
    assert!(root.exists());
    assert!(bin.names().is_empty());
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

#[test]
fn move_and_recycle_records_carry_size() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = root.join("sized.txt");
    std::fs::write(&src, vec![b'x'; 1234]).unwrap();
    let dst = root.join("Dest").join("sized.txt");
    let p = plan_with(root, vec![mv(src.clone(), dst.clone())]);
    let mut j = Journal::create(&root.join("runs"), "run-size", root).unwrap();
    execute::execute(&p, &policy(), &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    let records = journal::read_records(&j.path).unwrap();
    let moved = records.iter().find(|r| r.op == "move").unwrap();
    assert_eq!(moved.size, Some(1234));
    let start = records.iter().find(|r| r.op == "run_start").unwrap();
    assert_eq!(start.origin, None);

    let junk = root.join("junk.txt");
    std::fs::write(&junk, vec![b'y'; 40]).unwrap();
    let mut j2 = Journal::create(&root.join("runs"), "run-rec", root).unwrap();
    let del = plan_with(
        root,
        vec![Action::Delete {
            path: junk,
            reason: "test".into(),
            kind: "junk".into(),
        }],
    );
    execute::execute(&del, &policy(), &FakeBin::new(root.join("bin2")), &mut j2, false).unwrap();
    let recs = journal::read_records(&j2.path).unwrap();
    let recycled = recs.iter().find(|r| r.op == "recycle").unwrap();
    assert_eq!(recycled.size, Some(40));
}

#[test]
fn legacy_journal_without_new_fields_still_parses() {
    let raw = r#"{"seq":1,"ts":"2026-01-01T00:00:00.000Z","op":"run_start","status":"info","detail":"C:\\x","path":"C:\\x"}
{"seq":2,"ts":"2026-01-01T00:00:01.000Z","op":"move","status":"done","src":"C:\\x\\a.jpg","dst":"C:\\x\\Images\\a.jpg"}
{"seq":3,"ts":"2026-01-01T00:00:02.000Z","op":"run_end","status":"completed"}"#;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("legacy.jsonl");
    std::fs::write(&p, raw).unwrap();
    let recs = organizer_core::journal::read_records(&p).unwrap();
    assert_eq!(recs.len(), 3);
    assert!(recs[1].size.is_none());
}

#[test]
fn execute_with_progress_reports_each_action() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut actions = Vec::new();
    for name in ["a.txt", "b.txt", "c.txt"] {
        let src = root.join(name);
        write(&src, "x");
        actions.push(mv(src, root.join("Dest").join(name)));
    }
    let p = plan_with(root, actions);
    let mut j = Journal::create(&root.join("runs"), "run-progress", root).unwrap();
    let mut seen: Vec<(usize, usize)> = Vec::new();
    execute::execute_with_progress(
        &p,
        &policy(),
        &FakeBin::new(root.join("bin")),
        &mut j,
        false,
        &mut |done, total| seen.push((done, total)),
    )
    .unwrap();
    assert_eq!(seen, vec![(1, 3), (2, 3), (3, 3)]);
}
