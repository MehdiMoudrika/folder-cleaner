mod common;

use common::{write, FakeBin};
use organizer_core::config::{Config, ConflictPolicy, Settings};
use organizer_core::execute;
use organizer_core::journal::{self, Journal};
use organizer_core::plan::{Action, Plan};
use organizer_core::safety::SafetyPolicy;
use organizer_core::undo;
use std::path::{Path, PathBuf};

fn policy() -> SafetyPolicy {
    SafetyPolicy::from_settings(&Settings {
        protect_system: false,
        ..Default::default()
    })
}

fn delete_plan(root: &Path, path: PathBuf) -> Plan {
    Plan {
        root: root.to_path_buf(),
        created_utc: "test".into(),
        conflict: ConflictPolicy::Rename,
        actions: vec![Action::Delete {
            path,
            reason: "test cleanup".into(),
            kind: "temp_leftover".into(),
        }],
    }
}

#[test]
fn cleanup_settings_defaults_and_old_config_compat() {
    let cfg = Config::default();
    assert_eq!(cfg.cleanup.duplicates_min_size, 4096);
    assert_eq!(cfg.cleanup.large_file_min_size, 104_857_600);
    assert_eq!(cfg.cleanup.cold_days, 180);
    assert_eq!(cfg.cleanup.installer_age_days, 90);

    // A phase-1 config without [cleanup] must still parse, with defaults.
    let old = "[settings]\nconflict = \"skip\"\n";
    let parsed: Config = toml::from_str(old).unwrap();
    assert_eq!(parsed.cleanup.cold_days, 180);
    assert_eq!(parsed.settings.conflict, ConflictPolicy::Skip);

    let s = cfg.to_toml().unwrap();
    let back: Config = toml::from_str(&s).unwrap();
    assert_eq!(back.cleanup.installer_age_days, 90);
}

#[test]
fn delete_plan_serde_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let p = delete_plan(dir.path(), dir.path().join("a.tmp"));
    let t = p.to_toml().unwrap();
    assert_eq!(Plan::from_toml(&t).unwrap(), p);
    let j = p.to_json().unwrap();
    assert_eq!(Plan::from_json(&j).unwrap(), p);
}

#[test]
fn delete_dry_run_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let victim = root.join("a.tmp");
    write(&victim, "x");
    let p = delete_plan(root, victim.clone());
    let mut j = Journal::memory("dry");
    let report = execute::execute(&p, &policy(), &FakeBin::new(root.join("bin")), &mut j, true).unwrap();
    assert_eq!(report.recycled.len(), 1);
    assert!(victim.exists());
}

#[test]
fn delete_apply_recycles_journals_and_undo_lists() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let victim = root.join("a.tmp");
    write(&victim, "precious");
    let p = delete_plan(root, victim.clone());
    let bin = FakeBin::new(root.join("bin"));
    let mut j = Journal::create(&root.join("runs"), "del-1", root).unwrap();
    let report = execute::execute(&p, &policy(), &bin, &mut j, false).unwrap();
    assert_eq!(report.recycled, vec![victim.clone()]);
    assert!(!victim.exists());
    assert_eq!(bin.names(), vec!["a.tmp".to_string()]);
    let records = journal::read_records(&j.path).unwrap();
    let rec = records.iter().find(|r| r.op == "recycle").unwrap();
    assert_eq!(rec.status, "done");
    assert!(rec.detail.as_deref().unwrap_or("").contains("test cleanup"));

    let u = undo::undo(&j.path, &policy(), false).unwrap();
    assert_eq!(u.manual_restore, vec![victim]);
    assert!(u.reversed.is_empty());
}

#[test]
fn delete_protected_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let protected = root.join("Protected");
    let victim = protected.join("a.tmp");
    write(&victim, "x");
    let p = delete_plan(root, victim.clone());
    let pol = SafetyPolicy::from_settings(&Settings {
        protect_system: false,
        extra_protected: vec![protected],
        ..Default::default()
    });
    let mut j = Journal::create(&root.join("runs"), "del-prot", root).unwrap();
    let report = execute::execute(&p, &pol, &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    assert!(report.recycled.is_empty());
    assert!(victim.exists());
}

#[test]
fn delete_missing_source_skips() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let p = delete_plan(root, root.join("ghost.tmp"));
    let mut j = Journal::create(&root.join("runs"), "del-ghost", root).unwrap();
    let report = execute::execute(&p, &policy(), &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    assert!(report.recycled.is_empty());
    assert_eq!(report.skipped.len(), 1);
}

#[test]
fn delete_nonempty_folder_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let folder = root.join("folder");
    write(&folder.join("inside.txt"), "x");
    let p = delete_plan(root, folder.clone());
    let mut j = Journal::create(&root.join("runs"), "del-dir", root).unwrap();
    let report = execute::execute(&p, &policy(), &FakeBin::new(root.join("bin")), &mut j, false).unwrap();
    assert!(report.recycled.is_empty());
    assert!(folder.join("inside.txt").exists());
}

#[test]
fn delete_empty_folder_recycled() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let folder = root.join("empty");
    std::fs::create_dir(&folder).unwrap();
    let p = delete_plan(root, folder.clone());
    let bin = FakeBin::new(root.join("bin"));
    let mut j = Journal::create(&root.join("runs"), "del-empty", root).unwrap();
    let report = execute::execute(&p, &policy(), &bin, &mut j, false).unwrap();
    assert_eq!(report.recycled, vec![folder.clone()]);
    assert!(!folder.exists());
    assert_eq!(bin.names(), vec!["empty".to_string()]);
}

fn nested_empty_plan(root: &Path) -> Plan {
    let parent = root.join("parent");
    let child = parent.join("empty2");
    std::fs::create_dir_all(&child).unwrap();
    // Child first (deepest-first), as exported by suggest.
    Plan {
        root: root.to_path_buf(),
        created_utc: "test".into(),
        conflict: ConflictPolicy::Rename,
        actions: vec![
            Action::Delete {
                path: child,
                reason: "empty folder".into(),
                kind: "empty_folder".into(),
            },
            Action::Delete {
                path: parent,
                reason: "empty folder".into(),
                kind: "empty_folder".into(),
            },
        ],
    }
}

#[test]
fn dry_run_simulates_nested_empty_removal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let p = nested_empty_plan(root);
    let mut j = Journal::memory("dry");
    let report = execute::execute(&p, &policy(), &FakeBin::new(root.join("bin")), &mut j, true).unwrap();
    assert_eq!(report.recycled.len(), 2, "parent must preview as removable after child");
    assert!(root.join("parent").join("empty2").exists());
    assert!(root.join("parent").exists());
}

#[test]
fn apply_nested_empty_child_first_recycles_both() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let p = nested_empty_plan(root);
    let bin = FakeBin::new(root.join("bin"));
    let mut j = Journal::create(&root.join("runs"), "del-nested", root).unwrap();
    let report = execute::execute(&p, &policy(), &bin, &mut j, false).unwrap();
    assert_eq!(report.recycled.len(), 2);
    assert!(!root.join("parent").exists());
}
