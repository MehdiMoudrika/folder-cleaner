mod common;

use common::write;
use organizer_core::cleanup::{self, Confidence, SuggestionKind};
use organizer_core::config::{CleanupSettings, Settings};
use organizer_core::safety::SafetyPolicy;
use organizer_core::scan;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn policy() -> SafetyPolicy {
    SafetyPolicy::from_settings(&Settings {
        protect_system: false,
        ..Default::default()
    })
}

fn small_settings() -> CleanupSettings {
    CleanupSettings {
        duplicates_min_size: 4,
        large_file_min_size: 10,
        cold_days: 1,
        installer_age_days: 30,
    }
}

fn run_suggest(root: &Path, settings: &CleanupSettings) -> cleanup::CleanupReport {
    let pol = policy();
    let scanned = scan::scan(root, &pol, &[], &[]).unwrap();
    cleanup::suggest(root, &pol, settings, &scanned, &[], &[]).unwrap()
}

fn of_kind(report: &cleanup::CleanupReport, kind: SuggestionKind) -> Vec<&cleanup::Suggestion> {
    report.suggestions.iter().filter(|s| s.kind == kind).collect()
}

fn set_times(path: &Path, modified: SystemTime, accessed: SystemTime) {
    let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_times(
        std::fs::FileTimes::new()
            .set_modified(modified)
            .set_accessed(accessed),
    )
    .unwrap();
}

#[test]
fn duplicates_found_one_kept_and_savings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let content = "x".repeat(100);
    write(&root.join("a.bin"), &content);
    write(&root.join("b.bin"), &content);
    write(&root.join("sub").join("c.bin"), &content);
    write(&root.join("d.bin"), &"y".repeat(100));

    let report = run_suggest(root, &small_settings());
    let dups = of_kind(&report, SuggestionKind::Duplicate);
    assert_eq!(dups.len(), 2, "keep one of three identical files");
    assert!(!dups.iter().any(|s| s.path.ends_with("a.bin")), "lexicographically first is kept");
    assert!(dups.iter().any(|s| s.path.ends_with("b.bin")));
    assert!(dups.iter().any(|s| s.path.ends_with("c.bin")));
    let g0 = dups[0].group.as_ref().unwrap();
    assert!(dups.iter().all(|s| s.group.as_ref() == Some(g0)));
    assert!(dups[0].reason.contains("a.bin"));
    assert_eq!(dups[0].confidence, Confidence::High);
    assert_eq!(report.potential_savings, 200);
    assert_eq!(report.scanned_files, 4);
}

#[test]
fn same_size_different_content_not_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(&root.join("a.bin"), &"x".repeat(100));
    write(&root.join("b.bin"), &"y".repeat(100));
    let report = run_suggest(root, &small_settings());
    assert!(of_kind(&report, SuggestionKind::Duplicate).is_empty());
}

#[test]
fn duplicates_min_size_filter() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(&root.join("a.bin"), &"x".repeat(100));
    write(&root.join("b.bin"), &"x".repeat(100));
    let settings = CleanupSettings {
        duplicates_min_size: 1000,
        ..small_settings()
    };
    let report = run_suggest(root, &settings);
    assert!(of_kind(&report, SuggestionKind::Duplicate).is_empty());
}

#[cfg(windows)]
#[test]
fn hardlink_twins_not_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("a.bin");
    write(&a, &"x".repeat(100));
    std::fs::hard_link(&a, root.join("b.bin")).unwrap();
    let report = run_suggest(root, &small_settings());
    assert!(of_kind(&report, SuggestionKind::Duplicate).is_empty());
}

#[cfg(windows)]
#[test]
fn locked_file_skipped_with_note_not_crash() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let content = "x".repeat(100);
    write(&root.join("a.bin"), &content);
    let b = root.join("b.bin");
    write(&b, &content);
    // Hold an exclusive handle: no sharing, so hashing cannot open b.bin.
    let _lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&b)
        .unwrap();
    let report = run_suggest(root, &small_settings());
    assert!(report
        .notes
        .iter()
        .any(|n| n.contains("could not read") && n.contains("b.bin")));
    assert!(of_kind(&report, SuggestionKind::Duplicate).is_empty());
}

#[test]
fn zero_byte_suggested() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(&root.join("empty.txt"), "");
    let report = run_suggest(root, &small_settings());
    let z = of_kind(&report, SuggestionKind::ZeroByte);
    assert_eq!(z.len(), 1);
    assert_eq!(z[0].size, 0);
    assert_eq!(z[0].confidence, Confidence::Medium);
}

#[test]
fn temp_patterns_suggested() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in [
        "a.tmp",
        "b.bak",
        "c.old",
        "~$report.docx",
        "d.crdownload",
        "e.partial",
        "f.organizer-part",
    ] {
        write(&root.join(name), "x");
    }
    write(&root.join("normal.txt"), "x");
    let report = run_suggest(root, &small_settings());
    let t = of_kind(&report, SuggestionKind::TempLeftover);
    assert_eq!(t.len(), 7);
    assert!(!report
        .suggestions
        .iter()
        .any(|s| s.path.ends_with("normal.txt")));
}

#[cfg(windows)]
#[test]
fn empty_folders_nested_and_root_never() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("empty1")).unwrap();
    std::fs::create_dir_all(root.join("parent").join("empty2")).unwrap();
    write(&root.join("withfile").join("x.txt"), "x");

    // A folder containing a junction must never be suggested empty.
    let outside = tempfile::tempdir().unwrap();
    let withjunction = root.join("withjunction");
    std::fs::create_dir(&withjunction).unwrap();
    let out = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            withjunction.join("j").to_str().unwrap(),
            outside.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    let report = run_suggest(root, &small_settings());
    let empties: Vec<PathBuf> = of_kind(&report, SuggestionKind::EmptyFolder)
        .iter()
        .map(|s| s.path.clone())
        .collect();
    assert!(empties.iter().any(|p| p.ends_with("empty1")));
    assert!(empties.iter().any(|p| p.ends_with("empty2")));
    assert!(empties.iter().any(|p| p.ends_with("parent")));
    assert!(!empties.iter().any(|p| p == root));
    assert!(!empties.iter().any(|p| p.ends_with("withfile")));
    assert!(!empties.iter().any(|p| p.ends_with("withjunction")));
}

#[test]
fn old_installer_heuristic() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old = root.join("Downloads").join("old.exe");
    let fresh = root.join("Downloads").join("fresh.exe");
    let elsewhere = root.join("Other").join("old.exe");
    write(&old, "x");
    write(&fresh, "x");
    write(&elsewhere, "x");
    let past = SystemTime::now() - Duration::from_secs(40 * 86400);
    set_times(&old, past, past);
    set_times(&elsewhere, past, past);

    let report = run_suggest(root, &small_settings());
    let inst = of_kind(&report, SuggestionKind::OldInstaller);
    assert_eq!(inst.len(), 1);
    assert!(inst[0].path.ends_with("old.exe"));
    assert!(inst[0].path.to_string_lossy().contains("Downloads"));
    assert_eq!(inst[0].confidence, Confidence::Low);
}

#[test]
fn large_cold_file_low_confidence_with_caveat() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cold = root.join("cold.bin");
    let recent = root.join("recent.bin");
    write(&cold, &"x".repeat(20));
    write(&recent, &"y".repeat(20));
    let now = SystemTime::now();
    let past = now - Duration::from_secs(2 * 86400);
    set_times(&cold, now, past);
    set_times(&recent, now, now);

    let report = run_suggest(root, &small_settings());
    let lc = of_kind(&report, SuggestionKind::LargeCold);
    assert_eq!(lc.len(), 1);
    assert!(lc[0].path.ends_with("cold.bin"));
    assert_eq!(lc[0].confidence, Confidence::Low);
    assert!(report.notes.iter().any(|n| n.contains("last-access")));
}

#[test]
fn protected_never_suggested() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let protected = root.join("Protected");
    let content = "x".repeat(100);
    write(&protected.join("dup1.bin"), &content);
    write(&protected.join("dup2.bin"), &content);
    write(&protected.join("junk.tmp"), "x");
    std::fs::create_dir(protected.join("emptydir")).unwrap();

    let settings = Settings {
        protect_system: false,
        extra_protected: vec![protected.clone()],
        ..Default::default()
    };
    let pol = SafetyPolicy::from_settings(&settings);
    let scanned = scan::scan(root, &pol, &[], &[]).unwrap();
    let report = cleanup::suggest(root, &pol, &small_settings(), &scanned, &[], &[]).unwrap();
    assert!(report
        .suggestions
        .iter()
        .all(|s| !s.path.starts_with(&protected)));
}

#[test]
fn empty_folders_exported_deepest_first() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("parent").join("empty2")).unwrap();
    let report = run_suggest(root, &small_settings());
    let empties: Vec<&cleanup::Suggestion> = of_kind(&report, SuggestionKind::EmptyFolder);
    let child_pos = empties.iter().position(|s| s.path.ends_with("empty2")).unwrap();
    let parent_pos = empties.iter().position(|s| s.path.ends_with("parent")).unwrap();
    assert!(child_pos < parent_pos, "children must be deleted before parents");
}

#[test]
fn excluded_empty_subtree_is_pruned_from_empty_folders() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let project = root.join("project");
    std::fs::create_dir_all(project.join("node_modules").join("pkg")).unwrap();

    let pol = policy();
    let scanned = scan::scan(root, &pol, &[], &[]).unwrap();
    let report = cleanup::suggest(
        root,
        &pol,
        &small_settings(),
        &scanned,
        &[],
        &[project.clone()],
    )
    .unwrap();
    let empties: Vec<&cleanup::Suggestion> = of_kind(&report, SuggestionKind::EmptyFolder);
    assert!(
        !empties
            .iter()
            .any(|s| s.path.starts_with(&project) || s.path == root),
        "excluded subtrees and their ancestors must not be offered as empty"
    );
}

#[test]
fn savings_equal_sum_of_suggested_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let content = "x".repeat(100);
    write(&root.join("a.bin"), &content);
    write(&root.join("b.bin"), &content);
    write(&root.join("j.tmp"), "12345");
    write(&root.join("zero.txt"), "");
    let report = run_suggest(root, &small_settings());
    let sum: u64 = report.suggestions.iter().map(|s| s.size).sum();
    assert_eq!(report.potential_savings, sum);
    assert!(sum >= 105);
}
