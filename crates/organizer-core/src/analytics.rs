//! Dashboard analytics computed from the run journals. Everything is derived
//! from real records: undone moves are excluded, bytes are only reported for
//! moves whose journal recorded a size, and unreadable lines never fail the
//! whole dashboard.

use crate::journal::OpRecord;
use crate::{Error, Result};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    pub moves: u64,
    pub bytes: u64,
    pub runs: u64,
    pub errors: u64,
    pub recycled: u64,
    pub recycled_bytes: u64,
    pub undos: u64,
    pub watch_runs: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayPoint {
    pub date: String,
    pub moves: u64,
    pub bytes: u64,
    pub runs: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CategoryUsage {
    pub label: String,
    pub moves: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Analytics {
    pub days: u32,
    pub totals: Totals,
    /// Equal-length window immediately before the current one; `None` when
    /// that window holds no runs, so the UI can show `--` instead of a delta.
    pub previous: Option<Totals>,
    pub daily: Vec<DayPoint>,
    pub categories: Vec<CategoryUsage>,
    /// True when every counted move has a recorded size.
    pub bytes_complete: bool,
    pub runs_without_size: u64,
}

pub fn compute(data_dir: &Path, days: u32) -> Result<Analytics> {
    compute_at(data_dir, days, Utc::now())
}

pub fn compute_at(data_dir: &Path, days: u32, now: DateTime<Utc>) -> Result<Analytics> {
    let days = days.max(1);
    let today = now.date_naive();
    let first = today - Duration::days(i64::from(days - 1));
    let previous_first = first - Duration::days(i64::from(days));

    let mut current = Aggregate::default();
    let mut previous = Aggregate::default();
    let mut previous_runs = 0u64;

    for path in journal_paths(&data_dir.join("runs"))? {
        let records = read_tolerant(&path);
        let Some(start) = records.iter().find(|r| r.op == "run_start") else {
            continue;
        };
        let Some(started) = parse_ts(&start.ts) else {
            continue;
        };
        let run_date = started.date_naive();
        let in_current = run_date >= first && run_date <= today;
        let in_previous = run_date >= previous_first && run_date < first;
        if !in_current && !in_previous {
            continue;
        }

        let root = start
            .path
            .clone()
            .or_else(|| start.detail.as_ref().map(PathBuf::from));
        let run = aggregate(&records, root.as_deref(), first, today);

        if in_current {
            current.absorb(run);
            current.totals.runs += 1;
            if start.origin.as_deref() == Some("watch") {
                current.totals.watch_runs += 1;
            }
            if let Some(bucket) = current.daily_runs.get_mut(&run_date) {
                *bucket += 1;
            } else {
                current.daily_runs.insert(run_date, 1);
            }
        } else {
            previous.absorb(run);
            previous.totals.runs += 1;
            previous_runs += 1;
        }
    }

    let mut daily = Vec::with_capacity(days as usize);
    for offset in 0..i64::from(days) {
        let date = first + Duration::days(offset);
        let (moves, bytes) = current.daily.get(&date).copied().unwrap_or((0, 0));
        daily.push(DayPoint {
            date: date.format("%Y-%m-%d").to_string(),
            moves,
            bytes,
            runs: current.daily_runs.get(&date).copied().unwrap_or(0),
        });
    }

    let mut categories: Vec<CategoryUsage> = current
        .categories
        .iter()
        .map(|(label, (moves, bytes))| CategoryUsage {
            label: label.clone(),
            moves: *moves,
            bytes: *bytes,
        })
        .collect();
    categories.sort_by(|a, b| b.moves.cmp(&a.moves).then_with(|| a.label.cmp(&b.label)));

    Ok(Analytics {
        days,
        totals: current.totals.clone(),
        previous: (previous_runs > 0).then_some(previous.totals),
        daily,
        categories,
        bytes_complete: !current.missing_size,
        runs_without_size: current.runs_without_size,
    })
}

#[derive(Default)]
struct Aggregate {
    totals: Totals,
    /// date -> (moves, bytes)
    daily: HashMap<NaiveDate, (u64, u64)>,
    daily_runs: HashMap<NaiveDate, u64>,
    /// label -> (moves, bytes)
    categories: HashMap<String, (u64, u64)>,
    missing_size: bool,
    runs_without_size: u64,
}

impl Aggregate {
    fn absorb(&mut self, other: Aggregate) {
        self.totals.moves += other.totals.moves;
        self.totals.bytes += other.totals.bytes;
        self.totals.errors += other.totals.errors;
        self.totals.recycled += other.totals.recycled;
        self.totals.recycled_bytes += other.totals.recycled_bytes;
        self.totals.undos += other.totals.undos;
        self.totals.watch_runs += other.totals.watch_runs;
        for (date, (moves, bytes)) in other.daily {
            let entry = self.daily.entry(date).or_default();
            entry.0 += moves;
            entry.1 += bytes;
        }
        for (label, (moves, bytes)) in other.categories {
            let entry = self.categories.entry(label).or_default();
            entry.0 += moves;
            entry.1 += bytes;
        }
        self.missing_size |= other.missing_size;
        self.runs_without_size += other.runs_without_size;
    }
}

fn aggregate(
    records: &[OpRecord],
    root: Option<&Path>,
    first: NaiveDate,
    today: NaiveDate,
) -> Aggregate {
    // `undo_move` is journaled like a move: src is where the file was put by
    // the original move (the organized path) and dst is where it was restored
    // to. Pairing on dst is what links an undo back to the move it reverses;
    // pairing on src would never match.
    let undone: HashSet<PathBuf> = records
        .iter()
        .filter(|r| r.op == "undo_move" && r.status == "done")
        .filter_map(|r| r.dst.clone())
        .collect();
    let move_sources: HashSet<PathBuf> = records
        .iter()
        .filter(|r| r.op == "move" && r.status == "done")
        .filter_map(|r| r.src.clone())
        .collect();
    // An undo whose original move is not in this journal still has to reduce
    // the headline count, but never below zero.
    let unpaired_undos = undone
        .iter()
        .filter(|src| !move_sources.contains(*src))
        .count() as u64;

    let mut agg = Aggregate::default();
    let mut effective = 0u64;
    for rec in records.iter().filter(|r| r.op == "move" && r.status == "done") {
        if let Some(src) = &rec.src {
            if undone.contains(src) {
                continue;
            }
        }
        effective += 1;
        if rec.size.is_some() {
            agg.totals.bytes += rec.size.unwrap_or(0);
        } else {
            agg.missing_size = true;
        }
        if let Some(dst) = &rec.dst {
            let entry = agg.categories.entry(category_label(root, dst)).or_default();
            entry.0 += 1;
            if let Some(size) = rec.size {
                entry.1 += size;
            }
        }
        if let Some(date) = parse_ts(&rec.ts).map(|t| t.date_naive()) {
            if date >= first && date <= today {
                let entry = agg.daily.entry(date).or_default();
                entry.0 += 1;
                if let Some(size) = rec.size {
                    entry.1 += size;
                }
            }
        }
    }
    agg.totals.moves = effective.saturating_sub(unpaired_undos);
    agg.totals.errors = records.iter().filter(|r| r.status == "error").count() as u64;
    agg.totals.recycled = records
        .iter()
        .filter(|r| r.op == "recycle" && r.status == "done")
        .count() as u64;
    agg.totals.recycled_bytes = records
        .iter()
        .filter(|r| r.op == "recycle" && r.status == "done")
        .filter_map(|r| r.size)
        .sum::<u64>();
    agg.totals.undos = undone.len() as u64;
    if agg.missing_size {
        agg.runs_without_size = 1;
    }
    agg
}

/// Category is the first folder component of `dst` relative to the run root.
/// Destinations outside the root fall back to their parent folder name.
fn category_label(root: Option<&Path>, dst: &Path) -> String {
    if let Some(root) = root {
        if let Ok(rel) = dst.strip_prefix(root) {
            let components: Vec<_> = rel.components().collect();
            if components.len() >= 2 {
                return components[0].as_os_str().to_string_lossy().into_owned();
            }
        }
    }
    dst.parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "(root)".into())
}

fn journal_paths(runs_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    match std::fs::read_dir(runs_dir) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    paths.push(path);
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(Error::Journal(format!(
                "read {}: {e}",
                runs_dir.display()
            )))
        }
    }
    paths.sort();
    Ok(paths)
}

/// Parse a journal line-by-line, skipping anything unreadable. One corrupt
/// line must not hide the rest of the run.
fn read_tolerant(path: &Path) -> Vec<OpRecord> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { continue };
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(rec) = serde_json::from_str::<OpRecord>(&line) {
            out.push(rec);
        }
    }
    out
}

fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}
