use eframe::egui;
use organizer_core::cleanup::CleanupReport;
use organizer_core::config::Config;
use organizer_core::execute::{self, RunReport, WindowsBin};
use organizer_core::journal::{self, Journal};
use organizer_core::plan::Plan;
use organizer_core::safety::SafetyPolicy;
use organizer_core::undo::UndoReport;
use organizer_core::{cleanup, plan, rules, scan, undo};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

pub enum Msg {
    Plan(Plan),
    Preview(RunReport),
    Executed(RunReport, String),
    Suggestions(CleanupReport),
    UndoPreview(UndoReport, PathBuf),
    Undone(UndoReport),
    Folder(Option<PathBuf>),
    Error(String),
}

pub enum Job {
    ScanPlan {
        root: PathBuf,
        cfg: Config,
        data_dir: PathBuf,
        config_path: PathBuf,
    },
    Preview {
        plan: Plan,
        cfg: Config,
    },
    /// Applies a plan: Move actions move, Delete actions recycle.
    Execute {
        plan: Plan,
        cfg: Config,
        data_dir: PathBuf,
    },
    Suggest {
        root: PathBuf,
        cfg: Config,
        data_dir: PathBuf,
        config_path: PathBuf,
    },
    UndoPreview {
        journal: PathBuf,
        cfg: Config,
    },
    UndoApply {
        journal: PathBuf,
        cfg: Config,
    },
    Browse,
}

/// One thread per job; panics become Msg::Error, never a dead UI.
pub fn spawn(job: Job, tx: Sender<Msg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(job, &tx)));
        match result {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let _ = tx.send(Msg::Error(e));
            }
            Err(_) => {
                let _ = tx.send(Msg::Error("worker panicked; see console".into()));
            }
        }
        ctx.request_repaint();
    });
}

fn run(job: Job, tx: &Sender<Msg>) -> Result<(), String> {
    let send = |m: Msg| tx.send(m).map_err(|_| "UI channel closed".to_string());
    match job {
        Job::ScanPlan {
            root,
            cfg,
            data_dir,
            config_path,
        } => {
            let policy = SafetyPolicy::from_settings(&cfg.settings);
            let rs = rules::compile(&cfg, &policy).map_err(|e| e.to_string())?;
            let root = organizer_core::safety::canonical_lossy(&root);
            let scanned = scan::scan(
                &root,
                &policy,
                &cfg.settings.exclude_globs,
                &[data_dir, config_path],
            )
            .map_err(|e| e.to_string())?;
            let p = plan::build(&root, &scanned, &rs, cfg.settings.conflict);
            send(Msg::Plan(p))
        }
        Job::Preview { plan, cfg } => {
            let policy = SafetyPolicy::from_settings(&cfg.settings);
            let mut j = Journal::memory("preview");
            let report = execute::execute(&plan, &policy, &WindowsBin, &mut j, true)
                .map_err(|e| e.to_string())?;
            send(Msg::Preview(report))
        }
        Job::Execute {
            plan,
            cfg,
            data_dir,
        } => {
            let policy = SafetyPolicy::from_settings(&cfg.settings);
            let runs = data_dir.join("runs");
            let run_id = journal::new_run_id(&runs);
            let mut j = Journal::create(&runs, &run_id, &plan.root).map_err(|e| e.to_string())?;
            let report = execute::execute(&plan, &policy, &WindowsBin, &mut j, false)
                .map_err(|e| e.to_string())?;
            send(Msg::Executed(report, run_id))
        }
        Job::Suggest {
            root,
            cfg,
            data_dir,
            config_path,
        } => {
            let policy = SafetyPolicy::from_settings(&cfg.settings);
            let root = organizer_core::safety::canonical_lossy(&root);
            let exclude_paths = vec![data_dir.clone(), config_path];
            let scanned = scan::scan(&root, &policy, &cfg.settings.exclude_globs, &exclude_paths)
                .map_err(|e| e.to_string())?;
            let report = cleanup::suggest(
                &root,
                &policy,
                &cfg.cleanup,
                &scanned,
                &cfg.settings.exclude_globs,
                &exclude_paths,
            )
            .map_err(|e| e.to_string())?;
            send(Msg::Suggestions(report))
        }
        Job::UndoPreview { journal, cfg } => {
            let policy = SafetyPolicy::from_settings(&cfg.settings);
            let report = undo::undo(&journal, &policy, true).map_err(|e| e.to_string())?;
            send(Msg::UndoPreview(report, journal))
        }
        Job::UndoApply { journal, cfg } => {
            let policy = SafetyPolicy::from_settings(&cfg.settings);
            let report = undo::undo(&journal, &policy, false).map_err(|e| e.to_string())?;
            send(Msg::Undone(report))
        }
        Job::Browse => {
            let folder = rfd::FileDialog::new().pick_folder();
            send(Msg::Folder(folder))
        }
    }
}
