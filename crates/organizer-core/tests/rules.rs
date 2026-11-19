use organizer_core::catalog::Catalog;
use organizer_core::config::{Config, RuleConfig, Settings};
use organizer_core::rules::{self, RuleSet};
use organizer_core::safety::SafetyPolicy;
use organizer_core::scan::ScannedFile;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn file(path: &str, size: u64) -> ScannedFile {
    ScannedFile {
        path: PathBuf::from(path),
        size,
        modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_750_000_000),
        created: None,
        accessed: None,
        attrs: 0,
    }
}

fn compile_with(rules: Vec<RuleConfig>) -> RuleSet {
    // Isolate the user rules: an empty destination disables each catalog
    // extension, so no catalog rule is appended and "no match" keeps meaning
    // "none of the rules passed here matched".
    let filetypes = Catalog::builtin()
        .extensions()
        .map(|e| (e.to_string(), String::new()))
        .collect();
    let cfg = Config {
        settings: Settings {
            protect_system: false,
            ..Default::default()
        },
        rules,
        filetypes,
        ..Default::default()
    };
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    rules::compile(&cfg, &policy).unwrap()
}

fn ext_rule(name: &str, exts: &[&str], dest: &str) -> RuleConfig {
    RuleConfig {
        name: name.into(),
        extensions: exts.iter().map(|s| s.to_string()).collect(),
        destination: dest.into(),
        ..Default::default()
    }
}

#[test]
fn extension_match_is_case_insensitive() {
    let rs = compile_with(vec![ext_rule("Documents", &["pdf"], "Documents")]);
    assert!(rs.first_match(&file(r"C:\in\REPORT.PDF", 10)).is_some());
    assert!(rs.first_match(&file(r"C:\in\report.pdf", 10)).is_some());
    assert!(rs.first_match(&file(r"C:\in\report.txt", 10)).is_none());
}

#[test]
fn first_match_wins() {
    let rs = compile_with(vec![
        ext_rule("First", &["pdf"], "A"),
        ext_rule("Second", &["pdf"], "B"),
    ]);
    let m = rs.first_match(&file(r"C:\in\x.pdf", 1)).unwrap();
    assert_eq!(m.name, "First");
}

#[test]
fn file_without_extension_skips_extension_rules() {
    let rs = compile_with(vec![ext_rule("Documents", &["pdf"], "Documents")]);
    assert!(rs.first_match(&file(r"C:\in\README", 1)).is_none());
}

#[test]
fn empty_conditions_rule_is_catch_all() {
    let rs = compile_with(vec![RuleConfig {
        name: "Everything".into(),
        destination: "All".into(),
        ..Default::default()
    }]);
    assert!(rs.first_match(&file(r"C:\in\whatever.xyz", 1)).is_some());
}

#[test]
fn glob_and_regex_conditions() {
    let mut r = ext_rule("G", &["txt"], "G");
    r.name_glob = Some("invoice_*".into());
    let rs = compile_with(vec![r]);
    assert!(rs.first_match(&file(r"C:\in\invoice_2026.txt", 1)).is_some());
    assert!(rs.first_match(&file(r"C:\in\notes.txt", 1)).is_none());

    let mut r2 = ext_rule("R", &["txt"], "R");
    r2.name_regex = Some(r"^v\d+\.txt$".into());
    let rs2 = compile_with(vec![r2]);
    assert!(rs2.first_match(&file(r"C:\in\v12.txt", 1)).is_some());
    assert!(rs2.first_match(&file(r"C:\in\version12.txt", 1)).is_none());
}

#[test]
fn size_bounds_are_inclusive() {
    let mut r = ext_rule("S", &["bin"], "S");
    r.min_size = Some(100);
    r.max_size = Some(200);
    let rs = compile_with(vec![r]);
    assert!(rs.first_match(&file(r"C:\in\a.bin", 100)).is_some());
    assert!(rs.first_match(&file(r"C:\in\a.bin", 200)).is_some());
    assert!(rs.first_match(&file(r"C:\in\a.bin", 99)).is_none());
    assert!(rs.first_match(&file(r"C:\in\a.bin", 201)).is_none());
}

#[test]
fn modified_date_bounds_are_inclusive() {
    // 1_750_000_000 = 2025-06-15T12:26:40Z (local date may shift by timezone;
    // use wide bounds around it that hold in any timezone).
    let mut r = ext_rule("D", &["txt"], "D");
    r.modified_after = Some("2025-06-01".into());
    r.modified_before = Some("2025-06-30".into());
    let rs = compile_with(vec![r]);
    assert!(rs.first_match(&file(r"C:\in\a.txt", 1)).is_some());

    let mut r2 = ext_rule("D2", &["txt"], "D2");
    r2.modified_after = Some("2026-01-01".into());
    let rs2 = compile_with(vec![r2]);
    assert!(rs2.first_match(&file(r"C:\in\a.txt", 1)).is_none());
}

#[test]
fn created_condition_requires_created_metadata() {
    let mut r = ext_rule("C", &["txt"], "C");
    r.created_after = Some("2020-01-01".into());
    let rs = compile_with(vec![r]);
    // created: None -> condition cannot be satisfied.
    assert!(rs.first_match(&file(r"C:\in\a.txt", 1)).is_none());
    let mut f = file(r"C:\in\a.txt", 1);
    f.created = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_750_000_000));
    assert!(rs.first_match(&f).is_some());
}

#[test]
fn source_under_prefix_condition() {
    let mut r = ext_rule("U", &["txt"], "U");
    r.source_under = Some(PathBuf::from(r"C:\downloads"));
    let rs = compile_with(vec![r]);
    assert!(rs.first_match(&file(r"C:\downloads\a.txt", 1)).is_some());
    assert!(rs.first_match(&file(r"C:\elsewhere\a.txt", 1)).is_none());
}

#[test]
fn destination_tokens_and_relative_join() {
    let f = file(r"C:\in\a.txt", 1);
    let root = Path::new(r"C:\in");
    let dt = chrono::DateTime::<chrono::Local>::from(f.modified);
    let expected = root
        .join("Documents")
        .join(dt.format("%Y").to_string())
        .join(dt.format("%m").to_string());
    assert_eq!(
        rules::render_destination("Documents/{year}/{month}", &f, root),
        expected
    );
    assert_eq!(
        rules::render_destination(r"D:\abs\dest", &f, root),
        PathBuf::from(r"D:\abs\dest")
    );
}

#[test]
fn compile_rejects_invalid_rules() {
    let bad_regex = RuleConfig {
        name_regex: Some("(".into()),
        ..ext_rule("Bad", &["txt"], "X")
    };
    let bad_glob = RuleConfig {
        name_glob: Some("[a-".into()),
        ..ext_rule("Bad", &["txt"], "X")
    };
    let empty_dest = ext_rule("Bad", &["txt"], "");
    let bad_date = RuleConfig {
        modified_after: Some("15/06/2025".into()),
        ..ext_rule("Bad", &["txt"], "X")
    };
    for r in [bad_regex, bad_glob, empty_dest, bad_date] {
        let cfg = Config {
            settings: Settings {
                protect_system: false,
                ..Default::default()
            },
            rules: vec![r],
            ..Default::default()
        };
        let policy = SafetyPolicy::from_settings(&cfg.settings);
        assert!(rules::compile(&cfg, &policy).is_err());
    }
}

#[test]
fn compile_rejects_protected_absolute_destination() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        settings: Settings {
            protect_system: false,
            extra_protected: vec![dir.path().to_path_buf()],
            ..Default::default()
        },
        rules: vec![ext_rule("Bad", &["txt"], dir.path().to_str().unwrap())],
        ..Default::default()
    };
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    assert!(rules::compile(&cfg, &policy).is_err());
}
