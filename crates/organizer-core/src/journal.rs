use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

/// One journal line (JSONL). Append-only, flushed per operation, so a crash
/// mid-run still leaves an undoable record of everything that completed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpRecord {
    pub seq: u64,
    pub ts: String,
    /// run_start | move | recycle | run_end | undo_start | undo_move | undo_end
    pub op: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub src: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub dst: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub rule: Option<String>,
    /// done | error | info
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub detail: Option<String>,
    /// Size in bytes at the time of the operation, when metadata was
    /// available. Legacy journals omit it (and still parse).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub size: Option<u64>,
    /// What started the run, e.g. "watch". Manual runs leave it unset.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub origin: Option<String>,
}

impl OpRecord {
    pub fn new(op: &str, status: &str) -> Self {
        Self {
            seq: 0,
            ts: now(),
            op: op.into(),
            src: None,
            dst: None,
            path: None,
            rule: None,
            status: status.into(),
            detail: None,
            size: None,
            origin: None,
        }
    }

    pub fn recycle(path: &Path) -> Self {
        let mut r = Self::new("recycle", "done");
        r.path = Some(path.to_path_buf());
        r
    }

    pub fn info(op: &str, detail: &str) -> Self {
        let mut r = Self::new(op, "info");
        r.detail = Some(detail.into());
        r
    }
}

fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub struct Journal {
    pub run_id: String,
    pub path: PathBuf,
    writer: BufWriter<Box<dyn Write>>,
    seq: u64,
}

impl Journal {
    pub fn create(runs_dir: &Path, run_id: &str, root: &Path) -> Result<Journal> {
        Self::create_tagged(runs_dir, run_id, root, None)
    }

    /// Same as [`Journal::create`], tagging `run_start` with what caused the
    /// run (e.g. "watch"). `origin` is additive; old journals lack it.
    pub fn create_tagged(
        runs_dir: &Path,
        run_id: &str,
        root: &Path,
        origin: Option<&str>,
    ) -> Result<Journal> {
        fs::create_dir_all(runs_dir)
            .map_err(|e| Error::Journal(format!("create runs dir: {e}")))?;
        let path = runs_dir.join(format!("{run_id}.jsonl"));
        if path.exists() {
            return Err(Error::Journal(format!(
                "journal {} already exists",
                path.display()
            )));
        }
        let file =
            File::create(&path).map_err(|e| Error::Journal(format!("create journal: {e}")))?;
        let mut j = Journal {
            run_id: run_id.into(),
            path,
            writer: BufWriter::new(Box::new(file)),
            seq: 0,
        };
        let mut start = OpRecord::info("run_start", &root.display().to_string());
        start.path = Some(root.to_path_buf());
        start.origin = origin.map(|o| o.to_string());
        j.push(start)?;
        Ok(j)
    }

    /// Reopen an existing journal for appending (used by undo).
    pub fn append(path: &Path) -> Result<Journal> {
        let existing = read_records(path)?;
        let seq = existing.len() as u64;
        let run_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("run")
            .to_string();
        let file = OpenOptions::new()
            .append(true)
            .open(path)
            .map_err(|e| Error::Journal(format!("open journal: {e}")))?;
        Ok(Journal {
            run_id,
            path: path.to_path_buf(),
            writer: BufWriter::new(Box::new(file)),
            seq,
        })
    }

    /// In-memory journal for dry-runs: nothing is written to disk.
    pub fn memory(run_id: &str) -> Journal {
        Journal {
            run_id: run_id.into(),
            path: PathBuf::new(),
            writer: BufWriter::new(Box::new(Vec::new())),
            seq: 0,
        }
    }

    pub fn push(&mut self, mut rec: OpRecord) -> Result<()> {
        self.seq += 1;
        rec.seq = self.seq;
        if rec.ts.is_empty() {
            rec.ts = now();
        }
        let line = serde_json::to_string(&rec).map_err(|e| Error::Journal(e.to_string()))?;
        writeln!(self.writer, "{line}")
            .map_err(|e| Error::Journal(format!("write journal: {e}")))?;
        self.writer
            .flush()
            .map_err(|e| Error::Journal(format!("flush journal: {e}")))?;
        Ok(())
    }

    pub fn finish(&mut self, status: &str) -> Result<()> {
        self.push(OpRecord::new("run_end", status))
    }
}

pub fn read_records(path: &Path) -> Result<Vec<OpRecord>> {
    let file = File::open(path)
        .map_err(|e| Error::Journal(format!("open {}: {e}", path.display())))?;
    let mut out = Vec::new();
    for (i, line) in BufReader::new(file).lines().enumerate() {
        let line = line.map_err(|e| Error::Journal(format!("read journal: {e}")))?;
        if line.trim().is_empty() {
            continue;
        }
        let rec: OpRecord = serde_json::from_str(&line)
            .map_err(|e| Error::Journal(format!("journal line {}: {e}", i + 1)))?;
        out.push(rec);
    }
    Ok(out)
}

pub fn new_run_id(runs_dir: &Path) -> String {
    let base = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut id = base.clone();
    let mut n = 2;
    while runs_dir.join(format!("{id}.jsonl")).exists() {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}
