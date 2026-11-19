use organizer_core::config::{Config, ConflictPolicy, Settings};
use organizer_core::plan::{self, Action, Plan};
use organizer_core::rules;
use organizer_core::safety::SafetyPolicy;
use organizer_core::scan;
use std::fs;
use std::path::{Path, PathBuf};

fn policy_with(extra: Vec<PathBuf>) -> SafetyPolicy {
    let settings = Settings {
        protect_system: false,
        extra_protected: extra,
        ..Default::default()
    };
    SafetyPolicy::from_settings(&settings)
}

fn write(path: &Path, content: &str) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn scan_collects_files_with_metadata() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("a.txt"), "hello");
    let result = scan::scan(dir.path(), &policy_with(vec![]), &[], &[]).unwrap();
    assert_eq!(result.files.len(), 1);
    assert_eq!(result.files[0].size, 5);
    assert!(result.files[0].path.ends_with("a.txt"));
    assert!(result.errors.is_empty());
}

#[cfg(windows)]
#[test]
fn scan_skips_hidden_and_system_by_default() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("normal.txt"), "n");
    write(&dir.path().join("hidden.txt"), "h");
    write(&dir.path().join("sys.txt"), "s");
    std::process::Command::new("attrib")
        .args(["+h", dir.path().join("hidden.txt").to_str().unwrap()])
        .output()
        .unwrap();
    std::process::Command::new("attrib")
        .args(["+s", dir.path().join("sys.txt").to_str().unwrap()])
        .output()
        .unwrap();
    let result = scan::scan(dir.path(), &policy_with(vec![]), &[], &[]).unwrap();
    let names: Vec<String> = result
        .files
        .iter()
        .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["normal.txt".to_string()]);
    assert_eq!(result.skipped.len(), 2);
}

#[cfg(windows)]
#[test]
fn scan_include_hidden_option() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("hidden.txt"), "h");
    std::process::Command::new("attrib")
        .args(["+h", dir.path().join("hidden.txt").to_str().unwrap()])
        .output()
        .unwrap();
    let settings = Settings {
        protect_system: false,
        include_hidden: true,
        ..Default::default()
    };
    let policy = SafetyPolicy::from_settings(&settings);
    let result = scan::scan(dir.path(), &policy, &[], &[]).unwrap();
    assert_eq!(result.files.len(), 1);
}

#[cfg(windows)]
#[test]
fn scan_skips_reserved_names() {
    let dir = tempfile::tempdir().unwrap();
    // Reserved names can only be created through verbatim paths.
    let verbatim = PathBuf::from(format!(r"\\?\{}\CON.txt", dir.path().display()));
    fs::write(&verbatim, "x").unwrap();
    let result = scan::scan(dir.path(), &policy_with(vec![]), &[], &[]).unwrap();
    assert!(result.files.is_empty());
    assert!(result
        .skipped
        .iter()
        .any(|s| s.reason.to_lowercase().contains("reserved")));
}

#[test]
fn scan_exclude_globs() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("keep.txt"), "k");
    write(&dir.path().join("download.part"), "p");
    let result = scan::scan(
        dir.path(),
        &policy_with(vec![]),
        &["*.part".to_string()],
        &[],
    )
    .unwrap();
    assert_eq!(result.files.len(), 1);
    assert!(result.files[0].path.ends_with("keep.txt"));
}

#[test]
fn scan_prunes_protected_subtree() {
    let dir = tempfile::tempdir().unwrap();
    let protected = dir.path().join("protected");
    write(&protected.join("secret.txt"), "s");
    write(&dir.path().join("open.txt"), "o");
    let result = scan::scan(dir.path(), &policy_with(vec![protected]), &[], &[]).unwrap();
    assert_eq!(result.files.len(), 1);
    assert!(result.files[0].path.ends_with("open.txt"));
}

#[test]
fn scan_protected_root_errors() {
    let dir = tempfile::tempdir().unwrap();
    let err = scan::scan(dir.path(), &policy_with(vec![dir.path().to_path_buf()]), &[], &[]);
    assert!(err.is_err());
}

#[cfg(windows)]
#[test]
fn scan_does_not_descend_junctions() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    write(&outside.path().join("outside.txt"), "o");
    let junction = root.path().join("junction");
    let out = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            junction.to_str().unwrap(),
            outside.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "mklink failed: {:?}", out);
    let result = scan::scan(root.path(), &policy_with(vec![]), &[], &[]).unwrap();
    assert!(result.files.is_empty(), "junction was descended");
    assert!(result
        .skipped
        .iter()
        .any(|s| s.path == junction && s.reason.to_lowercase().contains("reparse")));
}

#[cfg(windows)]
#[test]
fn scan_handles_long_paths() {
    let dir = tempfile::tempdir().unwrap();
    let mut deep = dir.path().to_path_buf();
    for _ in 0..30 {
        deep = deep.join("subdirectory0123456789");
    }
    assert!(deep.as_os_str().len() > 260);
    let verbatim = PathBuf::from(format!(r"\\?\{}", deep.display()));
    fs::create_dir_all(&verbatim).unwrap();
    fs::write(verbatim.join("deep.txt"), "d").unwrap();
    let result = scan::scan(dir.path(), &policy_with(vec![]), &[], &[]).unwrap();
    assert!(result.files.iter().any(|f| f.path.ends_with("deep.txt")));
}

#[test]
fn plan_moves_and_already_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(&root.join("photo.jpg"), "p");
    write(&root.join("Images").join("old.png"), "o");
    write(&root.join("mystery.xyz"), "m");
    let cfg = Config {
        settings: Settings {
            protect_system: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    let rs = rules::compile(&cfg, &policy).unwrap();
    let scanned = scan::scan(root, &policy, &[], &[]).unwrap();
    let p = plan::build(root, &scanned, &rs, ConflictPolicy::Rename);

    let moves: Vec<&Action> = p
        .actions
        .iter()
        .filter(|a| matches!(a, Action::Move { .. }))
        .collect();
    assert_eq!(moves.len(), 1);
    match moves[0] {
        Action::Move { src, dst, rule } => {
            assert!(src.ends_with("photo.jpg"));
            assert_eq!(dst, &root.join("Images").join("photo.jpg"));
            assert_eq!(rule, "Images");
        }
        _ => unreachable!(),
    }
    assert!(p.actions.iter().any(|a| matches!(a, Action::Skip { reason, .. } if reason.contains("already in destination"))));
    // mystery.xyz is unmatched: no action at all.
    assert!(!p.actions.iter().any(|a| match a {
        Action::Move { src, .. } | Action::Skip { src, .. } => src.ends_with("mystery.xyz"),
        Action::Delete { path, .. } => path.ends_with("mystery.xyz"),
    }));
}

#[test]
fn plan_serde_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(&root.join("photo.jpg"), "p");
    let cfg = Config {
        settings: Settings {
            protect_system: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    let rs = rules::compile(&cfg, &policy).unwrap();
    let scanned = scan::scan(root, &policy, &[], &[]).unwrap();
    let p = plan::build(root, &scanned, &rs, ConflictPolicy::Rename);

    let t = p.to_toml().unwrap();
    let p2 = Plan::from_toml(&t).unwrap();
    assert_eq!(p, p2);

    let j = p.to_json().unwrap();
    let p3 = Plan::from_json(&j).unwrap();
    assert_eq!(p, p3);
}
