use chrono::{DateTime, Duration, Utc};
use organizer_core::analytics;
use serde_json::json;
use std::path::Path;

const NOW: &str = "2026-11-19T12:00:00.000Z";

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(NOW).unwrap().with_timezone(&Utc)
}

fn ts_days_ago(days: i64) -> String {
    (now() - Duration::days(days))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

fn write_run(dir: &Path, id: &str, lines: &[String]) {
    let runs = dir.join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(runs.join(format!("{id}.jsonl")), lines.join("\n")).unwrap();
}

fn start(seq: u64, ts: &str, root: &str) -> String {
    json!({
        "seq": seq, "ts": ts, "op": "run_start", "status": "info",
        "detail": root, "path": root
    })
    .to_string()
}

fn start_watch(seq: u64, ts: &str, root: &str) -> String {
    json!({
        "seq": seq, "ts": ts, "op": "run_start", "status": "info",
        "detail": root, "path": root, "origin": "watch"
    })
    .to_string()
}

fn mv(seq: u64, ts: &str, src: &str, dst: &str, size: Option<u64>) -> String {
    let mut v = json!({
        "seq": seq, "ts": ts, "op": "move", "status": "done",
        "src": src, "dst": dst, "rule": "Test"
    });
    if let Some(s) = size {
        v["size"] = json!(s);
    }
    v.to_string()
}

fn undo(seq: u64, ts: &str, from: &str, to: &str) -> String {
    // Same shape as execute's journal: src is the organized path being
    // reversed, dst is where it was restored to.
    json!({
        "seq": seq, "ts": ts, "op": "undo_move", "status": "done",
        "src": from, "dst": to
    })
    .to_string()
}

fn recycle(seq: u64, ts: &str, path: &str, size: Option<u64>) -> String {
    let mut v = json!({
        "seq": seq, "ts": ts, "op": "recycle", "status": "done", "path": path
    });
    if let Some(s) = size {
        v["size"] = json!(s);
    }
    v.to_string()
}

fn end(seq: u64, ts: &str, status: &str) -> String {
    json!({ "seq": seq, "ts": ts, "op": "run_end", "status": status }).to_string()
}

#[test]
fn counts_moves_bytes_and_categories() {
    let dir = tempfile::tempdir().unwrap();
    let root = r"C:\root";
    let a = ts_days_ago(2);
    write_run(
        dir.path(),
        "run-a",
        &[
            start(1, &a, root),
            mv(2, &a, r"C:\root\a.jpg", r"C:\root\Images\a.jpg", Some(100)),
            mv(3, &a, r"C:\root\b.png", r"C:\root\Images\b.png", Some(300)),
            mv(4, &a, r"C:\root\c.mp3", r"C:\root\Audio\c.mp3", Some(50)),
            end(5, &a, "completed"),
        ],
    );
    let b = ts_days_ago(0);
    write_run(
        dir.path(),
        "run-b",
        &[
            start(1, &b, root),
            mv(2, &b, r"C:\root\d.apk", r"C:\root\Apps\d.apk", Some(40)),
            json!({
                "seq": 3, "ts": b, "op": "move", "status": "error",
                "src": r"C:\root\locked.bin", "detail": "locked"
            })
            .to_string(),
            recycle(4, &b, r"C:\root\junk.tmp", Some(4000)),
            end(5, &b, "completed_with_errors"),
        ],
    );
    // A run just outside the 30-day window but inside the previous window.
    let old = ts_days_ago(40);
    write_run(
        dir.path(),
        "run-old",
        &[
            start(1, &old, root),
            mv(2, &old, r"C:\root\old.txt", r"C:\root\Documents\old.txt", Some(10)),
            end(3, &old, "completed"),
        ],
    );

    let a = analytics::compute_at(dir.path(), 30, now()).unwrap();
    assert_eq!(a.days, 30);
    assert_eq!(a.totals.moves, 4);
    assert_eq!(a.totals.bytes, 490);
    assert_eq!(a.totals.runs, 2);
    assert_eq!(a.totals.errors, 1);
    assert_eq!(a.totals.recycled, 1);
    assert_eq!(a.totals.recycled_bytes, 4000);
    assert_eq!(a.totals.undos, 0);
    assert_eq!(a.totals.watch_runs, 0);
    assert!(a.bytes_complete);
    assert_eq!(a.runs_without_size, 0);

    assert_eq!(a.categories[0].label, "Images");
    assert_eq!(a.categories[0].moves, 2);
    assert_eq!(a.categories[0].bytes, 400);

    assert_eq!(a.daily.len(), 30);
    let today = a.daily.last().unwrap();
    assert_eq!(today.date, "2026-11-19");
    assert_eq!(today.moves, 1);
    assert_eq!(today.bytes, 40);
    assert_eq!(today.runs, 1);
    let two_days = &a.daily[a.daily.len() - 3];
    assert_eq!(two_days.moves, 3);
    assert_eq!(two_days.bytes, 450);

    let previous = a.previous.expect("previous window has a run");
    assert_eq!(previous.runs, 1);
    assert_eq!(previous.moves, 1);
}

#[test]
fn undone_moves_do_not_count() {
    let dir = tempfile::tempdir().unwrap();
    let root = r"C:\root";
    let a = ts_days_ago(1);
    write_run(
        dir.path(),
        "run-a",
        &[
            start(1, &a, root),
            mv(2, &a, r"C:\root\a.jpg", r"C:\root\Images\a.jpg", Some(100)),
            mv(3, &a, r"C:\root\b.jpg", r"C:\root\Images\b.jpg", Some(300)),
            undo(4, &a, r"C:\root\Images\a.jpg", r"C:\root\a.jpg"),
            end(5, &a, "completed"),
        ],
    );
    let a = analytics::compute_at(dir.path(), 7, now()).unwrap();
    assert_eq!(a.totals.moves, 1);
    assert_eq!(a.totals.bytes, 300);
    assert_eq!(a.totals.undos, 1);
    assert_eq!(a.categories[0].moves, 1);
    assert_eq!(a.categories[0].bytes, 300);
    // Nothing may remain in the day bucket of the reversed move.
    assert_eq!(a.daily.iter().map(|day| day.moves).sum::<u64>(), 1);
    assert_eq!(a.daily.iter().map(|day| day.bytes).sum::<u64>(), 300);
}

#[test]
fn legacy_runs_count_files_but_not_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let root = r"C:\root";
    let a = ts_days_ago(1);
    write_run(
        dir.path(),
        "run-legacy",
        &[
            start(1, &a, root),
            mv(2, &a, r"C:\root\a.jpg", r"C:\root\Images\a.jpg", None),
            mv(3, &a, r"C:\root\b.jpg", r"C:\root\Images\b.jpg", None),
            end(4, &a, "completed"),
        ],
    );
    let a = analytics::compute_at(dir.path(), 7, now()).unwrap();
    assert_eq!(a.totals.moves, 2);
    assert_eq!(a.totals.bytes, 0);
    assert!(!a.bytes_complete);
    assert_eq!(a.runs_without_size, 1);
}

#[test]
fn old_runs_outside_window_are_ignored_and_empty_dir_is_zeroed() {
    let dir = tempfile::tempdir().unwrap();
    let root = r"C:\root";
    let old = ts_days_ago(40);
    write_run(
        dir.path(),
        "run-old",
        &[
            start(1, &old, root),
            mv(2, &old, r"C:\root\a.txt", r"C:\root\Documents\a.txt", Some(5)),
            end(3, &old, "completed"),
        ],
    );
    let a = analytics::compute_at(dir.path(), 30, now()).unwrap();
    assert_eq!(a.totals.runs, 0);
    assert_eq!(a.totals.moves, 0);
    assert_eq!(a.daily.len(), 30);
    assert!(a.daily.iter().all(|d| d.moves == 0 && d.bytes == 0));
    assert_eq!(a.previous.unwrap().runs, 1);

    let empty = tempfile::tempdir().unwrap();
    let z = analytics::compute_at(empty.path(), 30, now()).unwrap();
    assert_eq!(z.totals.runs, 0);
    assert_eq!(z.daily.len(), 30);
    assert!(z.previous.is_none());
    assert!(z.categories.is_empty());
}

#[test]
fn corrupt_lines_are_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let root = r"C:\root";
    let a = ts_days_ago(1);
    write_run(
        dir.path(),
        "run-bad",
        &[
            start(1, &a, root),
            "{ this is not json".to_string(),
            mv(2, &a, r"C:\root\a.jpg", r"C:\root\Images\a.jpg", Some(7)),
            end(3, &a, "completed"),
        ],
    );
    let a = analytics::compute_at(dir.path(), 7, now()).unwrap();
    assert_eq!(a.totals.moves, 1);
    assert_eq!(a.totals.bytes, 7);
}

#[test]
fn watch_origin_counts_watch_runs() {
    let dir = tempfile::tempdir().unwrap();
    let root = r"C:\Watch";
    let a = ts_days_ago(1);
    write_run(
        dir.path(),
        "run-watch",
        &[
            start_watch(1, &a, root),
            mv(2, &a, r"C:\Watch\x.iso", r"C:\Watch\Disk Images\x.iso", Some(9)),
            end(3, &a, "completed"),
        ],
    );
    let a = analytics::compute_at(dir.path(), 7, now()).unwrap();
    assert_eq!(a.totals.watch_runs, 1);
    assert_eq!(a.totals.runs, 1);
}

#[test]
fn category_falls_back_to_destination_parent_outside_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = r"C:\root";
    let a = ts_days_ago(1);
    write_run(
        dir.path(),
        "run-out",
        &[
            start(1, &a, root),
            mv(
                2,
                &a,
                r"C:\root\a.bin",
                r"D:\Elsewhere\a.bin",
                Some(1),
            ),
            end(3, &a, "completed"),
        ],
    );
    let a = analytics::compute_at(dir.path(), 7, now()).unwrap();
    assert_eq!(a.categories[0].label, "Elsewhere");
}

#[test]
fn unbounded_days_is_clamped_to_one() {
    let dir = tempfile::tempdir().unwrap();
    let a = analytics::compute_at(dir.path(), 0, now()).unwrap();
    assert_eq!(a.days, 1);
    assert_eq!(a.daily.len(), 1);
}
