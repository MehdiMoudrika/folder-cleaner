use organizer_core::config::{Config, RuleConfig, Settings};
use organizer_core::plan;
use organizer_core::rules;
use organizer_core::safety::SafetyPolicy;
use organizer_core::scan;
use std::collections::BTreeMap;

fn settings() -> Settings {
    Settings {
        protect_system: false,
        ..Default::default()
    }
}

fn compile(cfg: &Config) -> rules::RuleSet {
    rules::compile(cfg, &SafetyPolicy::from_settings(&settings())).unwrap()
}

fn scan_dir(dir: &std::path::Path) -> scan::ScanResult {
    scan::scan(dir, &SafetyPolicy::from_settings(&settings()), &[], &[]).unwrap()
}

#[test]
fn catalog_fills_extensions_no_user_rule_claims() {
    let cfg = Config::default();
    let rs = compile(&cfg);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("game.apk"), "x").unwrap();
    std::fs::write(dir.path().join("clip.srt"), "x").unwrap();
    let scanned = scan_dir(dir.path());
    let p = plan::build(dir.path(), &scanned, &rs, cfg.settings.conflict);
    let dests: Vec<String> = p
        .actions
        .iter()
        .filter_map(|a| match a {
            organizer_core::plan::Action::Move { dst, .. } => Some(
                dst.parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            ),
            _ => None,
        })
        .collect();
    assert!(dests.contains(&"Apps".to_string()), "{dests:?}");
    assert!(dests.contains(&"Subtitles".to_string()), "{dests:?}");
}

#[test]
fn user_rule_wins_over_catalog() {
    let mut cfg = Config::default();
    cfg.rules.insert(
        0,
        RuleConfig {
            name: "Mine".into(),
            extensions: vec!["apk".into()],
            destination: "MyApps".into(),
            ..Default::default()
        },
    );
    let rs = compile(&cfg);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("game.apk"), "x").unwrap();
    let scanned = scan_dir(dir.path());
    let p = plan::build(dir.path(), &scanned, &rs, cfg.settings.conflict);
    match &p.actions[0] {
        organizer_core::plan::Action::Move { dst, rule, .. } => {
            assert_eq!(rule, "Mine");
            assert!(dst.starts_with(dir.path().join("MyApps")));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn override_replaces_catalog_destination() {
    let mut cfg = Config::default();
    cfg.filetypes = BTreeMap::from([("srt".to_string(), "Documents/Subtitles".to_string())]);
    let rs = compile(&cfg);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.srt"), "x").unwrap();
    let scanned = scan_dir(dir.path());
    let p = plan::build(dir.path(), &scanned, &rs, cfg.settings.conflict);
    match &p.actions[0] {
        organizer_core::plan::Action::Move { dst, .. } => assert!(dst
            .starts_with(dir.path().join("Documents").join("Subtitles"))),
        other => panic!("{other:?}"),
    }
}

#[test]
fn empty_override_leaves_file_alone() {
    let mut cfg = Config::default();
    cfg.filetypes = BTreeMap::from([("torrent".to_string(), String::new())]);
    let rs = compile(&cfg);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.torrent"), "x").unwrap();
    let scanned = scan_dir(dir.path());
    let p = plan::build(dir.path(), &scanned, &rs, cfg.settings.conflict);
    assert!(p.actions.is_empty(), "{:?}", p.actions);
}

#[test]
fn filetypes_section_roundtrips_toml() {
    let mut cfg = Config::default();
    cfg.filetypes = BTreeMap::from([
        ("apk".to_string(), "Apps".to_string()),
        ("iso".to_string(), String::new()),
    ]);
    let text = cfg.to_toml().unwrap();
    assert!(text.contains("[filetypes]"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("organizer.toml");
    std::fs::write(&path, text).unwrap();
    let back = Config::load(&path).unwrap();
    assert_eq!(back.filetypes, cfg.filetypes);
}
