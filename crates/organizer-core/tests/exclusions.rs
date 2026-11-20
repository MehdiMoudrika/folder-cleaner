//! Exclusion path matching: verbatim prefixes, UNC, junctions and Windows case.

use organizer_core::config::Settings;
use organizer_core::safety::{self, SafetyPolicy};
use std::path::{Path, PathBuf};

fn policy_with(excluded: Vec<PathBuf>) -> SafetyPolicy {
    SafetyPolicy::from_settings(&Settings {
        protect_system: false,
        extra_protected: excluded,
        ..Default::default()
    })
}

#[cfg(windows)]
#[test]
fn verbatim_canonical_paths_match_plain_roots() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("main.rs"), "fn main() {}").unwrap();

    let plain = safety::canonical_lossy(&project);
    let verbatim = std::fs::canonicalize(&project).unwrap();
    assert!(
        verbatim.as_os_str().to_string_lossy().starts_with(r"\\?\"),
        "std::fs::canonicalize should produce a verbatim path"
    );
    assert_eq!(
        safety::canonical_lossy(&verbatim),
        plain,
        "dunce canonicalization must strip the verbatim prefix"
    );
    assert_eq!(
        safety::canonical_lossy(&verbatim),
        plain,
        "dunce canonicalization must strip the verbatim prefix"
    );
    assert!(
        safety::path_starts_with(&verbatim, &plain),
        "raw verbatim and plain forms must compare as the same root"
    );

    let policy = policy_with(vec![plain.clone()]);
    assert!(policy.is_protected(&verbatim.join("main.rs")));
}

#[cfg(windows)]
#[test]
fn unc_paths_compare_by_share_and_folder() {
    let base = Path::new(r"\\server\share\Projects\Alpha");
    assert!(safety::path_starts_with(
        Path::new(r"\\server\share\Projects\Alpha\src\main.rs"),
        base
    ));
    assert!(safety::path_starts_with(
        Path::new(r"\\SERVER\SHARE\projects\ALPHA\src\main.rs"),
        base
    ));
    assert!(!safety::path_starts_with(
        Path::new(r"\\server\other\Projects\Alpha\main.rs"),
        base
    ));
    assert!(!safety::path_starts_with(
        Path::new(r"\\server\share\Projects\Alphabet\main.rs"),
        base
    ));
}

#[cfg(windows)]
#[test]
fn nonexistent_tail_is_case_insensitive() {
    let dir = tempfile::tempdir().unwrap();
    let root = safety::canonical_lossy(dir.path());
    let excluded = root.join("Future").join("Project");
    let policy = policy_with(vec![excluded]);
    assert!(
        policy.is_protected(&root.join("future").join("project").join("file.txt")),
        "Windows must treat case variants of a not-yet-created exclusion as equal"
    );
}

#[cfg(windows)]
#[test]
fn junction_route_reaches_the_excluded_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let target = root.join("real").join("Project");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("main.rs"), "fn main() {}").unwrap();
    let link = root.join("link");
    let status = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            link.to_str().unwrap(),
            target.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success(), "could not create the junction fixture");

    let policy = policy_with(vec![safety::canonical_lossy(&target)]);
    assert!(
        policy.is_protected(&link.join("main.rs")),
        "a junction route must resolve to the protected target"
    );

    let policy_from_link = policy_with(vec![safety::canonical_lossy(&link)]);
    assert!(
        policy_from_link.is_protected(&target.join("main.rs")),
        "excluding the junction must protect the real target too"
    );
}
