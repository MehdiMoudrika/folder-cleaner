use organizer_core::config::{default_data_dir, default_rules, Config, ConflictPolicy, Settings};
use organizer_core::safety::{self, SafetyPolicy};
use std::path::PathBuf;

#[test]
fn data_dir_resolves_once_for_the_process() {
    let expected = default_data_dir();
    let handles: Vec<_> = (0..16)
        .map(|_| std::thread::spawn(default_data_dir))
        .collect();
    for handle in handles {
        assert_eq!(handle.join().unwrap(), expected);
    }
}

#[test]
fn default_config_round_trips_through_toml() {
    let cfg = Config::default();
    let s = cfg.to_toml().unwrap();
    let back: Config = toml::from_str(&s).unwrap();
    assert_eq!(back.rules.len(), cfg.rules.len());
    assert_eq!(back.settings.conflict, ConflictPolicy::Rename);
    assert_eq!(back.rules[0].destination, cfg.rules[0].destination);
}

#[test]
fn default_rules_cover_nine_categories() {
    let rules = default_rules();
    let names: Vec<&str> = rules.iter().map(|r| r.name.as_str()).collect();
    for expected in [
        "Executables",
        "Documents",
        "Images",
        "Videos",
        "Audio",
        "Archives",
        "ISOs",
        "Code",
        "Fonts",
    ] {
        assert!(names.contains(&expected), "missing category {expected}");
    }
}

#[test]
fn reserved_device_names_detected() {
    for name in ["CON", "NUL", "COM1", "LPT9", "con.txt", "CONIN$", "AUX.log"] {
        assert!(safety::is_reserved_name(name), "{name} should be reserved");
    }
    for name in ["report.pdf", "console.log", "com10.txt", "null"] {
        assert!(!safety::is_reserved_name(name), "{name} should be normal");
    }
}

#[test]
fn protected_prefix_match_includes_unborn_children() {
    let dir = tempfile::tempdir().unwrap();
    let sibling = tempfile::tempdir().unwrap();
    let settings = Settings {
        protect_system: false,
        extra_protected: vec![dir.path().to_path_buf()],
        ..Default::default()
    };
    let policy = SafetyPolicy::from_settings(&settings);
    // Existing child, and a child that does not exist yet (destination case).
    assert!(policy.is_protected(&dir.path().join("child.txt")));
    assert!(policy.is_protected(&dir.path().join("deep").join("unborn.txt")));
    assert!(!policy.is_protected(sibling.path()));
}

#[test]
fn long_path_helper_prefixes_only_long_absolute_paths() {
    let short = PathBuf::from(r"C:\x\y.txt");
    assert_eq!(safety::long_path(&short), short);

    let long = PathBuf::from(format!(r"C:\deep\{}", "a".repeat(300)));
    let verbatim = safety::long_path(&long);
    assert!(verbatim.as_os_str().to_string_lossy().starts_with(r"\\?\"));

    let unc = PathBuf::from(format!(r"\\server\share\{}", "b".repeat(300)));
    let verbatim_unc = safety::long_path(&unc);
    assert!(verbatim_unc
        .as_os_str()
        .to_string_lossy()
        .starts_with(r"\\?\UNC\server\share"));

    // Already-verbatim paths are left alone.
    assert_eq!(safety::long_path(&verbatim), verbatim);
}

#[test]
fn reparse_and_cloud_attribute_flags() {
    assert!(safety::is_reparse(safety::FILE_ATTRIBUTE_REPARSE_POINT));
    assert!(!safety::is_reparse(safety::FILE_ATTRIBUTE_HIDDEN));
    assert!(safety::is_cloud(safety::FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS));
    assert!(safety::is_cloud(safety::FILE_ATTRIBUTE_RECALL_ON_OPEN));
    assert!(safety::is_cloud(safety::FILE_ATTRIBUTE_OFFLINE));
    assert!(!safety::is_cloud(0x20)); // plain archive attribute
}
