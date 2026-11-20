use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use organizer_core::cleanup::{self, SuggestionKind};
use organizer_core::config::{self, Config};
use organizer_core::execute::{self, RunReport, WindowsBin};
use organizer_core::journal::{self, Journal};
use organizer_core::plan::{Action, Plan};
use organizer_core::safety::SafetyPolicy;
use organizer_core::{rules, scan, undo};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "organizer",
    version,
    about = "Safe rule-based file organizer. Dry-run by default; nothing changes without --apply."
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,

    /// Config file (default: organizer.toml next to the exe, else in the data dir)
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Data dir for journals (default: data/ next to the exe, else %LOCALAPPDATA%)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Write a default organizer.toml
    Init {
        /// Where to write (default: next to the exe, else in the data dir)
        path: Option<PathBuf>,
    },
    /// Scan and build a plan; print it and optionally save it for editing
    Plan {
        root: PathBuf,
        /// Save the plan to this file (.toml or .json)
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Preview a run (default) or execute it with --apply
    Run {
        root: PathBuf,
        /// Actually perform the moves (default is dry-run)
        #[arg(long)]
        apply: bool,
        /// Execute a previously saved (and possibly edited) plan file
        #[arg(long)]
        plan: Option<PathBuf>,
    },
    /// Suggest cleanup candidates (never deletes anything by itself)
    Suggest {
        root: PathBuf,
        /// Restrict to one category
        #[arg(long, value_enum, default_value = "all")]
        kind: KindFilter,
        /// Export suggestions as an editable Delete-action plan (.toml/.json)
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Watch a folder and auto-organize new files (moves only, journaled)
    Watch {
        root: PathBuf,
        #[arg(long, default_value = "5")]
        debounce_secs: u64,
    },
    /// Manage Windows Task Scheduler entries for scheduled runs
    Schedule {
        #[command(subcommand)]
        action: ScheduleAction,
    },
    /// List past runs
    History,
    /// Reverse a run (preview by default; --apply to execute)
    Undo {
        run_id: String,
        #[arg(long)]
        apply: bool,
    },
    /// Show the effective config and rules
    Rules,
}

#[derive(Subcommand)]
enum ScheduleAction {
    /// Create a daily scheduled run at HH:MM (24h)
    Add {
        root: PathBuf,
        #[arg(long)]
        time: String,
    },
    /// Remove the scheduled run for this folder
    Remove { root: PathBuf },
    /// List FolderOrganizer scheduled tasks
    List,
}

#[derive(Clone, Copy, ValueEnum)]
enum KindFilter {
    All,
    Duplicates,
    ZeroByte,
    Temp,
    EmptyFolders,
    LargeCold,
    OldInstallers,
}

impl KindFilter {
    fn matches(self, k: SuggestionKind) -> bool {
        match self {
            Self::All => true,
            Self::Duplicates => k == SuggestionKind::Duplicate,
            Self::ZeroByte => k == SuggestionKind::ZeroByte,
            Self::Temp => k == SuggestionKind::TempLeftover,
            Self::EmptyFolders => k == SuggestionKind::EmptyFolder,
            Self::LargeCold => k == SuggestionKind::LargeCold,
            Self::OldInstallers => k == SuggestionKind::OldInstaller,
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match &cli.command {
        Cmd::Init { path } => {
            let path = path
                .clone()
                .unwrap_or_else(config::locate_config);
            config::init_config(&path)?;
            println!("wrote default config: {}", path.display());
            println!("edit it, then: organizer plan <FOLDER>");
        }
        Cmd::Plan { root, out, json } => {
            let cfg = load_config(&cli)?;
            let (plan, _policy) = build_plan_for(root, &cfg, &cli)?;
            print_plan(&plan);
            if let Some(out) = out {
                let text = if *json || out.extension().is_some_and(|e| e == "json") {
                    plan.to_json()?
                } else {
                    plan.to_toml()?
                };
                fs::write(out, text).with_context(|| format!("writing {}", out.display()))?;
                println!("plan saved: {} (edit it, then: organizer run <ROOT> --plan <FILE> --apply)", out.display());
            }
        }
        Cmd::Run { root, apply, plan } => {
            let cfg = load_config(&cli)?;
            let (plan, policy) = match plan {
                Some(p) => {
                    let text =
                        fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
                    let plan = if p.extension().is_some_and(|e| e == "json") {
                        Plan::from_json(&text)?
                    } else {
                        Plan::from_toml(&text)?
                    };
                    (plan, SafetyPolicy::from_settings(&cfg.settings))
                }
                None => build_plan_for(root, &cfg, &cli)?,
            };
            if *apply {
                let runs = runs_dir(&cli);
                let run_id = journal::new_run_id(&runs);
                let mut j = Journal::create(&runs, &run_id, &plan.root)?;
                let report = execute::execute(&plan, &policy, &WindowsBin, &mut j, false)?;
                print_report(&report);
                println!("run id: {run_id}");
                println!("journal: {}", j.path.display());
                println!("undo preview: organizer undo {run_id}");
                println!("undo execute: organizer undo {run_id} --apply");
            } else {
                let mut j = Journal::memory("dry-run");
                let report = execute::execute(&plan, &policy, &WindowsBin, &mut j, true)?;
                print_report(&report);
                println!("dry-run: nothing changed. Re-run with --apply to execute.");
            }
        }
        Cmd::Suggest {
            root,
            kind,
            out,
            json,
        } => {
            let cfg = load_config(&cli)?;
            let policy = SafetyPolicy::from_settings(&cfg.settings);
            let root = organizer_core::safety::canonical_lossy(root);
            if !root.is_dir() {
                bail!("{} is not an existing directory", root.display());
            }
            let config_path = cli.config.clone().unwrap_or_else(config::locate_config);
            let exclude_paths = vec![data_dir(&cli), config_path];
            let scanned = scan::scan(&root, &policy, &cfg.settings.exclude_globs, &exclude_paths)?;
            let report = cleanup::suggest(
                &root,
                &policy,
                &cfg.cleanup,
                &scanned,
                &cfg.settings.exclude_globs,
                &exclude_paths,
            )?;
            let selected: Vec<&cleanup::Suggestion> = report
                .suggestions
                .iter()
                .filter(|s| kind.matches(s.kind))
                .collect();
            print_suggestions(&selected, &report.notes);
            let savings: u64 = selected.iter().map(|s| s.size).sum();
            println!(
                "summary: {} suggestions, potential savings {} (scanned {} files)",
                selected.len(),
                human_bytes(savings),
                report.scanned_files
            );
            if let Some(out) = out {
                let actions: Vec<Action> = selected
                    .iter()
                    .map(|s| Action::Delete {
                        path: s.path.clone(),
                        reason: s.reason.clone(),
                        kind: serde_json::to_value(s.kind)
                            .ok()
                            .and_then(|v| v.as_str().map(|s| s.to_string()))
                            .unwrap_or_else(|| "cleanup".into()),
                    })
                    .collect();
                let plan = Plan {
                    root: root.clone(),
                    created_utc: chrono::Utc::now()
                        .format("%Y-%m-%dT%H:%M:%SZ")
                        .to_string(),
                    conflict: cfg.settings.conflict,
                    actions,
                };
                let text = if *json || out.extension().is_some_and(|e| e == "json") {
                    plan.to_json()?
                } else {
                    plan.to_toml()?
                };
                fs::write(out, text)
                    .with_context(|| format!("writing {}", out.display()))?;
                println!(
                    "wrote {} delete actions to {} - edit to deselect, then: organizer run {} --plan {} --apply (Recycle Bin only)",
                    plan.actions.len(),
                    out.display(),
                    root.display(),
                    out.display()
                );
            } else {
                println!("nothing deleted. Use --out FILE to export an editable cleanup plan.");
            }
        }
        Cmd::Watch {
            root,
            debounce_secs,
        } => {
            let cfg = load_config(&cli)?;
            let dd = data_dir(&cli);
            let cfg_path = cli.config.clone().unwrap_or_else(config::locate_config);
            let (tx, rx) = std::sync::mpsc::channel();
            let handle = organizer_core::watch::spawn(
                root.clone(),
                cfg,
                dd,
                Some(cfg_path),
                std::time::Duration::from_secs(*debounce_secs),
                tx,
            )?;
            println!(
                "watching {} (debounce {}s). Ctrl+C to stop. Moves only, never deletes, journaled.",
                root.display(),
                debounce_secs
            );
            loop {
                match rx.recv() {
                    Ok(organizer_core::watch::WatchEvent::Started(p)) => {
                        println!("watch started: {}", p.display());
                    }
                    Ok(organizer_core::watch::WatchEvent::Organized {
                        root,
                        run_id,
                        moves,
                    }) => {
                        if moves > 0 {
                            println!(
                                "organized {moves} files in {} (run {run_id}, undo: organizer undo {run_id} --apply)",
                                root.display()
                            );
                        } else {
                            println!("no changes in {}", root.display());
                        }
                    }
                    Ok(organizer_core::watch::WatchEvent::Error(e)) => {
                        eprintln!("watch error: {e}");
                    }
                    Ok(organizer_core::watch::WatchEvent::Stopped(p)) => {
                        println!("watch stopped: {}", p.display());
                        break;
                    }
                    Err(_) => break,
                }
            }
            handle.stop();
        }
        Cmd::Schedule { action } => match action {
            ScheduleAction::Add { root, time } => {
                parse_time(time)?;
                let root = organizer_core::safety::canonical_lossy(root);
                if !root.is_dir() {
                    bail!("{} is not an existing directory", root.display());
                }
                let exe = std::env::current_exe()?;
                let name = task_name(&root);
                let args = create_args(&exe, &root, time, cli.data_dir.as_deref(), &name);
                let out = std::process::Command::new("schtasks").args(&args).output()?;
                if !out.status.success() {
                    bail!(
                        "schtasks failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    );
                }
                println!("scheduled daily at {time}: {name}");
                println!("runs: organizer run {} --apply", root.display());
            }
            ScheduleAction::Remove { root } => {
                let root = organizer_core::safety::canonical_lossy(root);
                let name = task_name(&root);
                let out = std::process::Command::new("schtasks")
                    .args(remove_args(&name))
                    .output()?;
                if !out.status.success() {
                    bail!(
                        "schtasks failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    );
                }
                println!("removed scheduled task: {name}");
            }
            ScheduleAction::List => {
                let out = std::process::Command::new("schtasks")
                    .args(["/Query", "/FO", "CSV", "/NH"])
                    .output()?;
                let text = String::from_utf8_lossy(&out.stdout);
                let mut found = false;
                for line in text.lines() {
                    if line.contains("FolderOrganizer") {
                        println!("{line}");
                        found = true;
                    }
                }
                if !found {
                    println!("no FolderOrganizer scheduled tasks");
                }
            }
        },
        Cmd::History => {
            let runs = runs_dir(&cli);
            if !runs.exists() {
                println!("no runs yet ({})", runs.display());
                return Ok(());
            }
            let mut entries: Vec<PathBuf> = fs::read_dir(&runs)?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
                .collect();
            entries.sort();
            println!("{:<20} {:<20} {:<10} {:<6} ROOT", "RUN", "STARTED", "STATUS", "MOVES");
            for p in entries {
                let records = journal::read_records(&p)?;
                let start = records.iter().find(|r| r.op == "run_start");
                let end = records.iter().rev().find(|r| r.op == "run_end");
                let undone = records.iter().any(|r| r.op == "undo_end");
                let moves = records
                    .iter()
                    .filter(|r| r.op == "move" && r.status == "done")
                    .count();
                let status = if undone {
                    "undone"
                } else {
                    end.map(|r| r.status.as_str()).unwrap_or("in-progress")
                };
                let run_id = p.file_stem().unwrap_or_default().to_string_lossy();
                let started = start.map(|r| r.ts.as_str()).unwrap_or("?");
                let root = start
                    .and_then(|r| r.path.as_ref())
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "?".into());
                println!("{run_id:<20} {started:<20} {status:<10} {moves:<6} {root}");
            }
        }
        Cmd::Undo { run_id, apply } => {
            let path = runs_dir(&cli).join(format!("{run_id}.jsonl"));
            if !path.exists() {
                bail!(
                    "no journal for run '{run_id}' in {} (see: organizer history)",
                    runs_dir(&cli).display()
                );
            }
            let cfg = load_config(&cli)?;
            let policy = SafetyPolicy::from_settings(&cfg.settings);
            let report = undo::undo(&path, &policy, !apply)?;
            for (from, to) in &report.reversed {
                println!("REVERSE {} -> {}", from.display(), to.display());
            }
            for (p, reason) in &report.skipped {
                println!("SKIP    {} ({reason})", p.display());
            }
            for (p, err) in &report.errors {
                println!("ERROR   {} ({err})", p.display());
            }
            if !report.manual_restore.is_empty() {
                println!("manual restore from the Recycle Bin (no automatic bin-restore API):");
                for p in &report.manual_restore {
                    println!("  BIN   {}", p.display());
                }
            }
            println!(
                "reversed: {}, manual restores: {}, skipped: {}, errors: {}",
                report.reversed.len(),
                report.manual_restore.len(),
                report.skipped.len(),
                report.errors.len()
            );
            if !apply {
                println!("dry-run: nothing changed. Re-run with --apply to execute.");
            }
        }
        Cmd::Rules => {
            let path = cli.config.clone().unwrap_or_else(config::locate_config);
            let cfg = load_config(&cli)?;
            println!("config: {}", path.display());
            println!(
                "conflict: {:?}, protect_system: {}, include_hidden: {}, include_system: {}",
                cfg.settings.conflict,
                cfg.settings.protect_system,
                cfg.settings.include_hidden,
                cfg.settings.include_system
            );
            if !cfg.settings.extra_protected.is_empty() {
                println!("extra protected:");
                for p in &cfg.settings.extra_protected {
                    println!("  {}", p.display());
                }
            }
            println!("rules (first match wins):");
            for (i, r) in cfg.rules.iter().enumerate() {
                let mut conds: Vec<String> = Vec::new();
                if !r.extensions.is_empty() {
                    conds.push(format!("ext: {}", r.extensions.join(",")));
                }
                if let Some(g) = &r.name_glob {
                    conds.push(format!("glob: {g}"));
                }
                if let Some(re) = &r.name_regex {
                    conds.push(format!("regex: {re}"));
                }
                if let Some(s) = r.min_size {
                    conds.push(format!("min_size: {s}"));
                }
                if let Some(s) = r.max_size {
                    conds.push(format!("max_size: {s}"));
                }
                if let Some(d) = &r.modified_after {
                    conds.push(format!("modified_after: {d}"));
                }
                if let Some(d) = &r.modified_before {
                    conds.push(format!("modified_before: {d}"));
                }
                if let Some(d) = &r.created_after {
                    conds.push(format!("created_after: {d}"));
                }
                if let Some(d) = &r.created_before {
                    conds.push(format!("created_before: {d}"));
                }
                if let Some(p) = &r.source_under {
                    conds.push(format!("source_under: {}", p.display()));
                }
                if conds.is_empty() {
                    conds.push("(catch-all)".into());
                }
                println!(
                    "  {}. {} [{}] -> {}",
                    i + 1,
                    r.name,
                    conds.join("; "),
                    r.destination
                );
            }
        }
    }
    Ok(())
}

fn load_config(cli: &Cli) -> Result<Config> {
    let path = cli.config.clone().unwrap_or_else(config::locate_config);
    if path.exists() {
        Config::load(&path).with_context(|| format!("loading {}", path.display()))
    } else {
        eprintln!(
            "note: no config at {}; using built-in defaults (organizer init)",
            path.display()
        );
        Ok(Config::default())
    }
}

fn data_dir(cli: &Cli) -> PathBuf {
    cli.data_dir.clone().unwrap_or_else(config::default_data_dir)
}

fn runs_dir(cli: &Cli) -> PathBuf {
    data_dir(cli).join("runs")
}

fn build_plan_for(root: &Path, cfg: &Config, cli: &Cli) -> Result<(Plan, SafetyPolicy)> {
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    let rs = rules::compile(cfg, &policy)?;
    let root = organizer_core::safety::canonical_lossy(root);
    if !root.is_dir() {
        bail!("{} is not an existing directory", root.display());
    }
    // Never organize the app's own data or config, even if inside the root.
    let config_path = cli.config.clone().unwrap_or_else(config::locate_config);
    let exclude_paths = vec![data_dir(cli), config_path];
    let scanned = scan::scan(&root, &policy, &cfg.settings.exclude_globs, &exclude_paths)?;
    let plan = organizer_core::plan::build(&root, &scanned, &rs, cfg.settings.conflict);
    Ok((plan, policy))
}

fn print_plan(plan: &Plan) {
    println!("plan for {} (conflict: {:?})", plan.root.display(), plan.conflict);
    for a in &plan.actions {
        if let Action::Move { src, dst, rule } = a {
            println!("MOVE  {} -> {}  [{}]", src.display(), dst.display(), rule);
        }
    }
    print_skip_summary(plan);
    println!(
        "summary: {} moves, {} skips (conflicts resolved at run time)",
        plan.move_count(),
        plan.skip_count()
    );
}

fn print_skip_summary(plan: &Plan) {
    let mut by_reason: BTreeMap<&str, usize> = BTreeMap::new();
    for a in &plan.actions {
        if let Action::Skip { reason, .. } = a {
            *by_reason.entry(reason.as_str()).or_default() += 1;
        }
    }
    for (reason, n) in by_reason {
        println!("SKIP  {n} x {reason}");
    }
}

fn print_suggestions(selected: &[&cleanup::Suggestion], notes: &[String]) {
    let sections: [(SuggestionKind, &str); 6] = [
        (SuggestionKind::Duplicate, "DUPLICATES (one copy of each group is kept)"),
        (SuggestionKind::TempLeftover, "TEMP / LEFTOVER FILES"),
        (SuggestionKind::ZeroByte, "ZERO-BYTE FILES"),
        (SuggestionKind::EmptyFolder, "EMPTY FOLDERS"),
        (SuggestionKind::OldInstaller, "OLD INSTALLERS (heuristic, low confidence)"),
        (SuggestionKind::LargeCold, "LARGE COLD FILES (low confidence, verify last-access)"),
    ];
    let mut idx = 0usize;
    for (kind, header) in sections {
        let group: Vec<&&cleanup::Suggestion> =
            selected.iter().filter(|s| s.kind == kind).collect();
        if group.is_empty() {
            continue;
        }
        let bytes: u64 = group.iter().map(|s| s.size).sum();
        println!("{header}  [{} items, {}]", group.len(), human_bytes(bytes));
        for s in group {
            idx += 1;
            let conf = match s.confidence {
                cleanup::Confidence::High => "high",
                cleanup::Confidence::Medium => "medium",
                cleanup::Confidence::Low => "low",
            };
            let fmt = |t: Option<std::time::SystemTime>| {
                t.map(|t| {
                    chrono::DateTime::<chrono::Local>::from(t)
                        .format("%Y-%m-%d")
                        .to_string()
                })
                .unwrap_or_else(|| "?".into())
            };
            println!("  [{idx}] {}", s.path.display());
            println!(
                "      {} | {conf} | modified {} | accessed {} | {}",
                human_bytes(s.size),
                fmt(s.last_modified),
                fmt(s.last_access),
                s.reason
            );
        }
    }
    for n in notes {
        println!("note: {n}");
    }
}

fn print_report(report: &RunReport) {
    let verb = if report.dry_run { "WOULD MOVE" } else { "MOVED" };
    for (src, dst) in &report.moves {
        println!("{verb:<10} {} -> {}", src.display(), dst.display());
    }
    for p in &report.recycled {
        let verb = if report.dry_run { "WOULD RECYCLE" } else { "RECYCLED" };
        println!("{verb:<10} {}", p.display());
    }
    let mut by_reason: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, reason) in &report.skipped {
        *by_reason.entry(reason.as_str()).or_default() += 1;
    }
    for (reason, n) in by_reason {
        println!("SKIP       {n} x {reason}");
    }
    for (p, err) in &report.errors {
        println!("ERROR      {} ({err})", p.display());
    }
    println!(
        "summary: {} moves, {} recycled, {} skipped, {} errors, {}",
        report.moves.len(),
        report.recycled.len(),
        report.skipped.len(),
        report.errors.len(),
        human_bytes(report.bytes)
    );
}

fn human_bytes(n: u64) -> String {
    const K: f64 = 1024.0;
    let x = n as f64;
    if x >= K * K * K {
        format!("{:.2} GiB", x / (K * K * K))
    } else if x >= K * K {
        format!("{:.2} MiB", x / (K * K))
    } else if x >= K {
        format!("{:.2} KiB", x / K)
    } else {
        format!("{n} B")
    }
}

fn parse_time(t: &str) -> Result<()> {
    chrono::NaiveTime::parse_from_str(t, "%H:%M")
        .with_context(|| format!("invalid time '{t}', expected HH:MM (24h)"))?;
    Ok(())
}

/// Stable, collision-resistant task name for a root folder.
fn task_name(root: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let label = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "drive".into());
    let label: String = label
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    root.to_string_lossy().hash(&mut h);
    format!("FolderOrganizer\\{}-{:08x}", label, h.finish() as u32)
}

fn create_args(
    exe: &Path,
    root: &Path,
    time: &str,
    data_dir: Option<&Path>,
    name: &str,
) -> Vec<String> {
    let mut tr = format!("\"{}\" run \"{}\" --apply", exe.display(), root.display());
    if let Some(dd) = data_dir {
        tr.push_str(&format!(" --data-dir \"{}\"", dd.display()));
    }
    vec![
        "/Create".into(),
        "/TN".into(),
        name.into(),
        "/TR".into(),
        tr,
        "/SC".into(),
        "DAILY".into(),
        "/ST".into(),
        time.into(),
        "/F".into(),
    ]
}

fn remove_args(name: &str) -> Vec<String> {
    vec!["/Delete".into(), "/TN".into(), name.into(), "/F".into()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_name_deterministic_and_sanitized() {
        let r = Path::new(r"C:\Users\me\Downloads");
        let a = task_name(r);
        assert_eq!(a, task_name(r));
        assert!(a.starts_with("FolderOrganizer\\Downloads-"));
        assert_ne!(a, task_name(Path::new(r"D:\Downloads")));
        let weird = task_name(Path::new(r"C:\a<b>c:d"));
        assert!(!weird.contains(['<', '>', ':']));
    }

    #[test]
    fn create_args_quotes_paths_with_spaces() {
        let args = create_args(
            Path::new(r"C:\my tools\organizer.exe"),
            Path::new(r"C:\Users\me\My Downloads"),
            "09:30",
            Some(Path::new(r"C:\my data")),
            r"FolderOrganizer\My Downloads-12345678",
        );
        assert_eq!(args[0], "/Create");
        assert_eq!(args[1], "/TN");
        assert_eq!(args[2], r"FolderOrganizer\My Downloads-12345678");
        assert_eq!(args[3], "/TR");
        assert_eq!(
            args[4],
            r#""C:\my tools\organizer.exe" run "C:\Users\me\My Downloads" --apply --data-dir "C:\my data""#
        );
        assert_eq!(args[5], "/SC");
        assert_eq!(args[6], "DAILY");
        assert_eq!(args[7], "/ST");
        assert_eq!(args[8], "09:30");
        assert_eq!(args[9], "/F");
    }

    #[test]
    fn remove_args_shape() {
        let args = remove_args(r"FolderOrganizer\x-1");
        assert_eq!(args, vec!["/Delete", "/TN", r"FolderOrganizer\x-1", "/F"]);
    }

    #[test]
    fn time_validation() {
        assert!(parse_time("09:30").is_ok());
        assert!(parse_time("23:59").is_ok());
        assert!(parse_time("24:00").is_err());
        assert!(parse_time("9:30am").is_err());
        assert!(parse_time("").is_err());
    }
}
