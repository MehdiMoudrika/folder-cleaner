mod common;

use common::{write, FakeBin};
use organizer_core::config::{Config, ConflictPolicy, Settings};
use organizer_core::execute;
use organizer_core::journal::Journal;
use organizer_core::plan::{self, Action, Plan};
use organizer_core::rules;
use organizer_core::safety::SafetyPolicy;
use organizer_core::scan;
use organizer_core::undo;
use std::path::Path;
use std::time::{Duration, SystemTime};

fn cfg() -> Config {
    Config {
        settings: Settings {
            protect_system: false,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn build_plan(root: &Path) -> (Plan, SafetyPolicy) {
    let c = cfg();
    let policy = SafetyPolicy::from_settings(&c.settings);
    let rs = rules::compile(&c, &policy).unwrap();
    let scanned = scan::scan(root, &policy, &[], &[]).unwrap();
    (plan::build(root, &scanned, &rs, ConflictPolicy::Rename), policy)
}

#[test]
fn full_roundtrip_restores_tree() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(&root.join("photo.jpg"), "p");
    write(&root.join("setup.exe"), "s");
    write(&root.join("notes.pdf"), "n");
    write(&root.join("sub").join("deep.png"), "d");

    let (p, policy) = build_plan(root);
    let bin = FakeBin::new(root.join("bin"));
    let mut j = Journal::create(&root.join("runs"), "rt-1", root).unwrap();
    execute::execute(&p, &policy, &bin, &mut j, false).unwrap();

    assert!(root.join("Images").join("photo.jpg").exists());
    assert!(root.join("Executables").join("setup.exe").exists());
    assert!(root.join("Documents").join("notes.pdf").exists());
    assert!(root.join("Images").join("deep.png").exists());
    assert!(!root.join("photo.jpg").exists());

    let report = undo::undo(&j.path, &policy, false).unwrap();
    assert_eq!(report.reversed.len(), 4);
    assert!(root.join("photo.jpg").exists());
    assert!(root.join("setup.exe").exists());
    assert!(root.join("notes.pdf").exists());
    assert!(root.join("sub").join("deep.png").exists());
    assert!(!root.join("Images").join("photo.jpg").exists());
    assert_eq!(std::fs::read_to_string(root.join("photo.jpg")).unwrap(), "p");
}

#[test]
fn undo_dry_run_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(&root.join("photo.jpg"), "p");
    let (p, policy) = build_plan(root);
    let mut j = Journal::create(&root.join("runs"), "rt-dry", root).unwrap();
    execute::execute(&p, &policy, &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    let report = undo::undo(&j.path, &policy, true).unwrap();
    assert_eq!(report.reversed.len(), 1);
    assert!(root.join("Images").join("photo.jpg").exists());
    assert!(!root.join("photo.jpg").exists());
}

#[test]
fn double_undo_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(&root.join("photo.jpg"), "p");
    let (p, policy) = build_plan(root);
    let mut j = Journal::create(&root.join("runs"), "rt-2", root).unwrap();
    execute::execute(&p, &policy, &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    undo::undo(&j.path, &policy, false).unwrap();
    assert!(undo::undo(&j.path, &policy, false).is_err());
}

#[test]
fn undo_lists_manual_recycle_restore() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = root.join("a.txt");
    let dst = root.join("Dest").join("a.txt");
    write(&src, "new");
    write(&dst, "old");
    let now = SystemTime::now();
    common::set_modified(&src, now);
    common::set_modified(&dst, now - Duration::from_secs(10_000));
    let p = Plan {
        root: root.to_path_buf(),
        created_utc: "test".into(),
        conflict: ConflictPolicy::OverwriteIfNewer,
        actions: vec![Action::Move {
            src: src.clone(),
            dst: dst.clone(),
            rule: "Test".into(),
        }],
    };
    let policy = SafetyPolicy::from_settings(&cfg().settings);
    let bin = FakeBin::new(root.join("bin"));
    let mut j = Journal::create(&root.join("runs"), "rt-ow", root).unwrap();
    execute::execute(&p, &policy, &bin, &mut j, false).unwrap();

    let report = undo::undo(&j.path, &policy, false).unwrap();
    assert_eq!(report.manual_restore, vec![dst.clone()]);
    assert!(src.exists(), "move must be reversed");
    assert!(!dst.exists(), "recycled file is not auto-restored");
    assert_eq!(bin.names(), vec!["a.txt".to_string()]);
}

#[test]
fn undo_partial_failure_is_not_marked_undone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = root.join("sub").join("a.txt");
    write(&src, "a");
    let (p, policy) = build_plan(root);
    let mut j = Journal::create(&root.join("runs"), "rt-partial", root).unwrap();
    execute::execute(&p, &policy, &FakeBin::new(root.join("bin")), &mut j, false).unwrap();

    // Make the original parent untraversable: a file where the folder was.
    std::fs::remove_dir_all(root.join("sub")).unwrap();
    write(&root.join("sub"), "blocker");

    let report = undo::undo(&j.path, &policy, false).unwrap();
    assert!(
        !report.errors.is_empty(),
        "creating the restore folder must fail"
    );
    let records = organizer_core::journal::read_records(&j.path).unwrap();
    assert!(
        !records.iter().any(|r| r.op == "undo_end"),
        "a failed undo must not be marked complete"
    );
}

#[test]
fn undo_rename_back_when_source_reoccupied() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = root.join("a.txt");
    write(&src, "original");
    let dst = root.join("Dest").join("a.txt");
    let p = Plan {
        root: root.to_path_buf(),
        created_utc: "test".into(),
        conflict: ConflictPolicy::Rename,
        actions: vec![Action::Move {
            src: src.clone(),
            dst: dst.clone(),
            rule: "Test".into(),
        }],
    };
    let policy = SafetyPolicy::from_settings(&cfg().settings);
    let mut j = Journal::create(&root.join("runs"), "rt-re", root).unwrap();
    execute::execute(&p, &policy, &FakeBin::new(root.join("bin")), &mut j, false).unwrap();

    // Someone recreates the original path before undo.
    write(&src, "occupant");
    let report = undo::undo(&j.path, &policy, false).unwrap();
    assert_eq!(report.reversed.len(), 1);
    assert_eq!(std::fs::read_to_string(&src).unwrap(), "occupant");
    let back = root.join("a (1).txt");
    assert!(back.exists(), "must rename back, never overwrite");
    assert_eq!(std::fs::read_to_string(&back).unwrap(), "original");
}
