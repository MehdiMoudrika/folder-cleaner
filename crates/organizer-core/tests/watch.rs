use organizer_core::config::{Config, Settings};
use organizer_core::watch::{self, WatchEvent, WatchSettings};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn cfg() -> Config {
    Config {
        settings: Settings {
            protect_system: false,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn write(path: &Path, content: &str) {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

#[test]
fn organize_once_moves_and_journals_then_noop() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let data = root.join("data");
    write(&root.join("photo.jpg"), "p");
    let (run_id, moves) = watch::organize_once(root, &cfg(), &data).unwrap();
    assert_eq!(moves, 1);
    assert!(!run_id.is_empty());
    assert!(root.join("Images").join("photo.jpg").exists());
    assert!(data.join("runs").join(format!("{run_id}.jsonl")).exists());

    // Second call: nothing to move, no new journal.
    let (run_id2, moves2) = watch::organize_once(root, &cfg(), &data).unwrap();
    assert_eq!(moves2, 0);
    assert!(run_id2.is_empty());
    assert_eq!(
        std::fs::read_dir(data.join("runs")).unwrap().count(),
        1
    );
}

#[test]
fn reload_exclusions_protects_next_pass() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let project = root.join("projects").join("alpha");
    let inbox = root.join("inbox");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::create_dir_all(&inbox).unwrap();
    write(&project.join("main.rs"), "fn main() {}");
    write(&inbox.join("photo.jpg"), "j");

    let config_path = root.join("organizer.toml");
    let mut saved = cfg();
    saved.settings.extra_protected = vec![project.clone()];
    std::fs::write(&config_path, saved.to_toml().unwrap()).unwrap();

    let data = root.join("data");
    // The watcher's spawn config has no exclusions; the pass must read the
    // saved list and leave the project untouched.
    let (run_id, moves) =
        watch::organize_once_reloading(root, &cfg(), &data, &config_path).unwrap();
    assert_eq!(
        moves,
        1,
        "config={}",
        std::fs::read_to_string(&config_path).unwrap()
    );
    assert!(!run_id.is_empty());
    assert!(project.join("main.rs").exists(), "project must stay intact");
    assert!(root.join("Images").join("photo.jpg").exists());
}

#[test]
fn watch_settings_serde_roundtrip() {
    let s = WatchSettings {
        enabled: true,
        folders: vec![std::path::PathBuf::from(r"C:\Users\me\Downloads")],
        debounce_secs: 7,
    };
    let t = toml::to_string(&s).unwrap();
    let back: WatchSettings = toml::from_str(&t).unwrap();
    assert_eq!(back.folders, s.folders);
    assert_eq!(back.debounce_secs, 7);
    assert!(back.enabled);
    let defaults: WatchSettings = toml::from_str("").unwrap();
    assert!(!defaults.enabled);
    assert_eq!(defaults.debounce_secs, 5);
}

fn wait_organized(rx: &mpsc::Receiver<WatchEvent>, budget: Duration) -> Option<(String, usize)> {
    let start = Instant::now();
    while start.elapsed() < budget {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(WatchEvent::Organized { run_id, moves, .. }) => return Some((run_id, moves)),
            Ok(_) => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
    None
}

#[test]
fn watch_auto_organizes_new_file_and_stops() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let data = root.join("data");
    let (tx, rx) = mpsc::channel();
    let handle = watch::spawn(
        root.clone(),
        cfg(),
        data,
        None,
        Duration::from_millis(300),
        tx,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    write(&root.join("song.mp3"), "s");
    let got = wait_organized(&rx, Duration::from_secs(20));
    assert!(got.is_some(), "watch did not organize the new file");
    assert_eq!(got.unwrap().1, 1);
    assert!(root.join("Audio").join("song.mp3").exists());
    let t0 = Instant::now();
    handle.stop();
    assert!(t0.elapsed() < Duration::from_secs(3), "stop must be responsive");
}

#[test]
fn watch_burst_coalesces_into_one_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let data = root.join("data");
    let (tx, rx) = mpsc::channel();
    let handle = watch::spawn(
        root.clone(),
        cfg(),
        data,
        None,
        Duration::from_millis(600),
        tx,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    write(&root.join("a.jpg"), "a");
    std::thread::sleep(Duration::from_millis(100));
    write(&root.join("b.jpg"), "b");
    std::thread::sleep(Duration::from_millis(100));
    write(&root.join("c.jpg"), "c");
    let got = wait_organized(&rx, Duration::from_secs(20));
    assert!(got.is_some());
    assert_eq!(got.unwrap().1, 3, "burst must coalesce into one run");
    assert_eq!(
        std::fs::read_dir(root.join("data").join("runs")).unwrap().count(),
        1
    );
    handle.stop();
}

#[test]
fn watch_never_deletes_and_ignores_data_dir_writes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let data = root.join("data");
    write(&root.join("leftover.tmp"), "t");
    let (tx, rx) = mpsc::channel();
    let handle = watch::spawn(
        root.clone(),
        cfg(),
        data,
        None,
        Duration::from_millis(300),
        tx,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    write(&root.join("photo.jpg"), "p");
    let got = wait_organized(&rx, Duration::from_secs(20));
    assert!(got.is_some());
    assert!(root.join("leftover.tmp").exists(), "watch must never delete");
    assert!(root.join("Images").join("photo.jpg").exists());
    handle.stop();
}

#[test]
fn guarded_watch_waits_for_op_lock() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let data = root.join("data");
    let lock = std::sync::Arc::new(std::sync::Mutex::new(()));
    let guard = lock.lock().unwrap();
    let (tx, rx) = mpsc::channel();
    let handle = watch::spawn_guarded(
        root.clone(),
        cfg(),
        data,
        None,
        Duration::from_millis(300),
        tx,
        lock.clone(),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    write(&root.join("held.jpg"), "h");
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        !root.join("Images").join("held.jpg").exists(),
        "watch ran while the operation lock was held"
    );
    drop(guard);
    let got = wait_organized(&rx, Duration::from_secs(20));
    assert!(got.is_some(), "watch did not run after the lock was released");
    assert!(root.join("Images").join("held.jpg").exists());
    handle.stop();
}
