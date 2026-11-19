use crate::helpers::{self, RuleDraft};
use crate::tray::{self, Tray, TrayEvent};
use crate::worker::{self, Job, Msg};
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use organizer_core::cleanup::{Confidence, Suggestion, SuggestionKind};
use organizer_core::config::{self, Config, ConflictPolicy};
use organizer_core::execute::RunReport;
use organizer_core::journal;
use organizer_core::plan::{Action, Plan};
use organizer_core::safety::SafetyPolicy;
use organizer_core::undo::UndoReport;
use organizer_core::watch::{WatchEvent, WatchHandle, WatchSettings};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

const TEAL: egui::Color32 = egui::Color32::from_rgb(20, 184, 166);
const AMBER: egui::Color32 = egui::Color32::from_rgb(245, 158, 11);
const CORAL: egui::Color32 = egui::Color32::from_rgb(239, 68, 68);

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Organize,
    Cleanup,
    Rules,
    History,
    Watch,
}

#[derive(Clone, Copy)]
enum BrowseTarget {
    OrganizeRoot,
    CleanupRoot,
    WatchFolder,
}

#[derive(Clone)]
enum Confirm {
    Execute { plan: Plan, deletes: bool },
    Undo { journal: PathBuf, report: UndoReport },
}

struct RunInfo {
    id: String,
    started: String,
    status: String,
    moves: usize,
    root: String,
    journal: PathBuf,
    undone: bool,
}

pub struct OrganizerApp {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    tab: Tab,
    cfg: Config,
    config_path: PathBuf,
    data_dir: PathBuf,
    root_text: String,
    cleanup_root: String,
    browse_target: BrowseTarget,
    busy: Option<String>,
    status: Option<(String, bool)>,
    plan_rows: Vec<(bool, Action)>,
    plan_root: PathBuf,
    preview: Option<RunReport>,
    sugg_rows: Vec<(bool, Suggestion)>,
    sugg_notes: Vec<String>,
    history: Vec<RunInfo>,
    confirm: Option<Confirm>,
    drafts: Vec<RuleDraft>,
    rules_error: Option<String>,
    watch_cfg: WatchSettings,
    watch_handles: Vec<(PathBuf, WatchHandle)>,
    watch_debounce_active: u64,
    wtx: Sender<WatchEvent>,
    wrx: Receiver<WatchEvent>,
    watch_log: VecDeque<String>,
    watch_add: String,
    tray: Option<Tray>,
    exit_requested: bool,
}

impl OrganizerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        let (tx, rx) = channel();
        let (wtx, wrx) = channel();
        let config_path = config::locate_config();
        let cfg = if config_path.exists() {
            Config::load(&config_path).unwrap_or_default()
        } else {
            Config::default()
        };
        let data_dir = config::default_data_dir();
        let watch_cfg = load_watch(&data_dir);
        let drafts = cfg.rules.iter().map(helpers::rule_to_draft).collect();
        let (tray, tray_err) = match tray::build(crate::icon::rgba().0, 32, 32) {
            Ok(t) => (Some(t), None),
            Err(e) => (None, Some(format!("tray unavailable: {e}"))),
        };
        let default_root = std::env::var("USERPROFILE")
            .map(|h| PathBuf::from(h).join("Downloads"))
            .ok()
            .filter(|p| p.is_dir())
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut app = Self {
            ctx,
            tx,
            rx,
            tab: Tab::Organize,
            cfg,
            config_path,
            data_dir,
            root_text: default_root.clone(),
            cleanup_root: default_root,
            browse_target: BrowseTarget::OrganizeRoot,
            busy: None,
            status: tray_err.map(|e| (e, true)),
            plan_rows: Vec::new(),
            plan_root: PathBuf::new(),
            preview: None,
            sugg_rows: Vec::new(),
            sugg_notes: Vec::new(),
            history: Vec::new(),
            confirm: None,
            drafts,
            rules_error: None,
            watch_debounce_active: watch_cfg.debounce_secs,
            watch_cfg,
            watch_handles: Vec::new(),
            wtx,
            wrx,
            watch_log: VecDeque::new(),
            watch_add: String::new(),
            tray,
            exit_requested: false,
        };
        app.refresh_history();
        if app.watch_cfg.enabled {
            app.reconcile_watch();
        }
        app
    }

    fn spawn(&mut self, label: &str, job: Job) {
        self.busy = Some(label.into());
        worker::spawn(job, self.tx.clone(), self.ctx.clone());
    }

    fn poll_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.busy = None;
            match msg {
                Msg::Plan(p) => {
                    self.plan_root = p.root.clone();
                    self.plan_rows = p
                        .actions
                        .into_iter()
                        .map(|a| (matches!(a, Action::Move { .. }), a))
                        .collect();
                    self.preview = None;
                    self.status = Some((
                        format!("plan ready: {} actions", self.plan_rows.len()),
                        false,
                    ));
                }
                Msg::Preview(r) => self.preview = Some(r),
                Msg::Executed(r, id) => {
                    self.status = Some((
                        format!(
                            "run {id}: {} moved, {} recycled, {} errors",
                            r.moves.len(),
                            r.recycled.len(),
                            r.errors.len()
                        ),
                        !r.errors.is_empty(),
                    ));
                    self.preview = None;
                    for (on, _) in &mut self.sugg_rows {
                        *on = false;
                    }
                    self.refresh_history();
                }
                Msg::Suggestions(rep) => {
                    self.sugg_rows = rep.suggestions.into_iter().map(|s| (false, s)).collect();
                    self.sugg_notes = rep.notes;
                    self.status = Some((
                        format!("{} suggestions", self.sugg_rows.len()),
                        false,
                    ));
                }
                Msg::UndoPreview(report, journal) => {
                    self.confirm = Some(Confirm::Undo { journal, report });
                }
                Msg::Undone(rep) => {
                    self.status = Some((
                        format!(
                            "undo: {} reversed, {} manual bin restores",
                            rep.reversed.len(),
                            rep.manual_restore.len()
                        ),
                        !rep.errors.is_empty(),
                    ));
                    self.refresh_history();
                }
                Msg::Folder(Some(p)) => match self.browse_target {
                    BrowseTarget::OrganizeRoot => self.root_text = p.display().to_string(),
                    BrowseTarget::CleanupRoot => self.cleanup_root = p.display().to_string(),
                    BrowseTarget::WatchFolder => {
                        if !self.watch_cfg.folders.contains(&p) {
                            self.watch_cfg.folders.push(p);
                        }
                    }
                },
                Msg::Folder(None) => {}
                Msg::Error(e) => self.status = Some((e, true)),
            }
        }
    }

    fn poll_watch(&mut self) {
        let mut organized = false;
        while let Ok(ev) = self.wrx.try_recv() {
            let line = match ev {
                WatchEvent::Started(p) => format!("watching {}", p.display()),
                WatchEvent::Organized { root, run_id, moves } => {
                    if moves > 0 {
                        organized = true;
                        format!(
                            "organized {moves} files in {} (run {run_id})",
                            root.display()
                        )
                    } else {
                        format!("no changes in {}", root.display())
                    }
                }
                WatchEvent::Error(e) => format!("ERROR {e}"),
                WatchEvent::Stopped(p) => format!("stopped {}", p.display()),
            };
            self.watch_log.push_back(line);
        }
        while self.watch_log.len() > 200 {
            self.watch_log.pop_front();
        }
        if organized {
            self.refresh_history();
        }
    }

    fn poll_tray(&mut self, ctx: &egui::Context) {
        let ev = self.tray.as_ref().and_then(tray::poll);
        match ev {
            Some(TrayEvent::Show) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Some(TrayEvent::Quit) => {
                self.exit_requested = true;
                self.shutdown();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }
    }

    fn watch_active(&self) -> bool {
        !self.watch_handles.is_empty()
    }

    fn shutdown(&mut self) {
        for (_, h) in self.watch_handles.drain(..) {
            h.stop();
        }
    }

    fn reconcile_watch(&mut self) {
        let want: Vec<PathBuf> = if self.watch_cfg.enabled {
            self.watch_cfg.folders.clone()
        } else {
            Vec::new()
        };
        let restart = self.watch_debounce_active != self.watch_cfg.debounce_secs;
        let mut kept = Vec::new();
        for (p, h) in self.watch_handles.drain(..) {
            if !restart && want.contains(&p) {
                kept.push((p, h));
            } else {
                h.stop();
            }
        }
        self.watch_handles = kept;
        self.watch_debounce_active = self.watch_cfg.debounce_secs;
        for p in want {
            if self.watch_handles.iter().any(|(q, _)| q == &p) {
                continue;
            }
            match organizer_core::watch::spawn(
                p.clone(),
                self.cfg.clone(),
                self.data_dir.clone(),
                Duration::from_secs(self.watch_cfg.debounce_secs),
                self.wtx.clone(),
            ) {
                Ok(h) => self.watch_handles.push((p, h)),
                Err(e) => self
                    .watch_log
                    .push_back(format!("ERROR start {}: {e}", p.display())),
            }
        }
    }

    fn save_watch(&self) {
        let path = self.data_dir.join("watch.toml");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = toml::to_string_pretty(&self.watch_cfg) {
            let _ = std::fs::write(path, text);
        }
    }

    fn save_cfg(&self) -> Result<(), String> {
        if let Some(parent) = self.config_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = self.cfg.to_toml().map_err(|e| e.to_string())?;
        std::fs::write(&self.config_path, text).map_err(|e| e.to_string())
    }

    fn save_rules(&mut self) {
        let mut rules = Vec::new();
        for d in &self.drafts {
            match helpers::draft_to_rule(d) {
                Ok(r) => rules.push(r),
                Err(e) => {
                    self.rules_error = Some(e);
                    return;
                }
            }
        }
        let mut cfg = self.cfg.clone();
        cfg.rules = rules;
        let policy = SafetyPolicy::from_settings(&cfg.settings);
        if let Err(e) = organizer_core::rules::compile(&cfg, &policy) {
            self.rules_error = Some(e.to_string());
            return;
        }
        self.cfg = cfg;
        match self.save_cfg() {
            Ok(()) => {
                self.rules_error = None;
                self.status = Some(("rules saved".into(), false));
            }
            Err(e) => self.rules_error = Some(e),
        }
    }

    fn refresh_history(&mut self) {
        self.history.clear();
        let runs = self.data_dir.join("runs");
        let Ok(rd) = std::fs::read_dir(&runs) else {
            return;
        };
        let mut paths: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
            .collect();
        paths.sort();
        for p in paths.into_iter().rev() {
            let Ok(records) = journal::read_records(&p) else {
                continue;
            };
            let start = records.iter().find(|r| r.op == "run_start");
            let end = records.iter().rev().find(|r| r.op == "run_end");
            let undone = records.iter().any(|r| r.op == "undo_end");
            let moves = records
                .iter()
                .filter(|r| r.op == "move" && r.status == "done")
                .count();
            self.history.push(RunInfo {
                id: p.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                started: start.map(|r| r.ts.clone()).unwrap_or_else(|| "?".into()),
                status: if undone {
                    "undone".into()
                } else {
                    end.map(|r| r.status.clone())
                        .unwrap_or_else(|| "in-progress".into())
                },
                moves,
                root: start
                    .and_then(|r| r.path.as_ref())
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "?".into()),
                journal: p,
                undone,
            });
        }
    }

    fn selected_plan(&self) -> Plan {
        Plan {
            root: self.plan_root.clone(),
            created_utc: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            conflict: self.cfg.settings.conflict,
            actions: helpers::selected_actions(&self.plan_rows),
        }
    }

    fn selected_delete_plan(&self) -> Plan {
        let actions = self
            .sugg_rows
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, s)| Action::Delete {
                path: s.path.clone(),
                reason: s.reason.clone(),
                kind: kind_label(s.kind).to_string(),
            })
            .collect();
        Plan {
            root: PathBuf::from(self.cleanup_root.trim()),
            created_utc: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            conflict: self.cfg.settings.conflict,
            actions,
        }
    }
}

impl eframe::App for OrganizerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_messages();
        self.poll_watch();
        self.poll_tray(ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.exit_requested && self.watch_active() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                self.shutdown();
            }
        }
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Organize, "Organize");
                ui.selectable_value(&mut self.tab, Tab::Cleanup, "Cleanup");
                ui.selectable_value(&mut self.tab, Tab::Rules, "Rules");
                ui.selectable_value(&mut self.tab, Tab::History, "History");
                ui.selectable_value(&mut self.tab, Tab::Watch, "Watch");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.busy.is_some() {
                        ui.spinner();
                    }
                    if let Some((msg, err)) = &self.status {
                        ui.colored_label(if *err { CORAL } else { TEAL }, msg);
                    }
                });
            });
            ui.add_space(2.);
        });
        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Organize => self.organize_tab(ui),
            Tab::Cleanup => self.cleanup_tab(ui),
            Tab::Rules => self.rules_tab(ui),
            Tab::History => self.history_tab(ui),
            Tab::Watch => self.watch_tab(ui),
        });
        if let Some(c) = self.confirm.clone() {
            self.confirm = self.confirm_window(ctx, c);
        }
        if self.busy.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        // Watch events arrive on a plain thread; without a tick the log
        // would only refresh on the next user input.
        if self.watch_active() {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown();
    }
}

impl OrganizerApp {
    fn root_row(&mut self, ui: &mut egui::Ui, which: BrowseTarget) {
        let mut browse = false;
        ui.horizontal(|ui| {
            ui.label("Folder:");
            let text = match which {
                BrowseTarget::OrganizeRoot => &mut self.root_text,
                BrowseTarget::CleanupRoot => &mut self.cleanup_root,
                BrowseTarget::WatchFolder => &mut self.watch_add,
            };
            ui.add_sized([420., 24.], egui::TextEdit::singleline(text));
            browse = ui.button("Browse...").clicked();
        });
        if browse {
            self.browse_target = which;
            self.spawn("Browsing...", Job::Browse);
        }
    }

    fn organize_tab(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.);
        self.root_row(ui, BrowseTarget::OrganizeRoot);
        ui.horizontal(|ui| {
            ui.label("Conflict:");
            let mut c = self.cfg.settings.conflict;
            egui::ComboBox::from_id_salt("conflict_policy")
                .selected_text(conflict_label(c))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut c, ConflictPolicy::Skip, "skip");
                    ui.selectable_value(&mut c, ConflictPolicy::Rename, "rename");
                    ui.selectable_value(
                        &mut c,
                        ConflictPolicy::OverwriteIfNewer,
                        "overwrite if newer",
                    );
                });
            if c != self.cfg.settings.conflict {
                self.cfg.settings.conflict = c;
                if let Err(e) = self.save_cfg() {
                    self.status = Some((e, true));
                }
            }
            if ui
                .add_enabled(self.busy.is_none(), egui::Button::new("Scan"))
                .clicked()
            {
                self.spawn(
                    "Scanning...",
                    Job::ScanPlan {
                        root: PathBuf::from(self.root_text.trim()),
                        cfg: self.cfg.clone(),
                        data_dir: self.data_dir.clone(),
                        config_path: self.config_path.clone(),
                    },
                );
            }
        });
        ui.separator();
        if self.plan_rows.is_empty() {
            ui.label("No plan yet. Pick a folder and Scan. Nothing changes without Execute.");
            return;
        }
        let mut select_all = false;
        let mut select_none = false;
        let mut do_preview = false;
        let mut do_execute = false;
        ui.horizontal(|ui| {
            select_all = ui.button("Select all moves").clicked();
            select_none = ui.button("Select none").clicked();
            let sel = self
                .plan_rows
                .iter()
                .filter(|(on, a)| *on && matches!(a, Action::Move { .. }))
                .count();
            ui.label(format!("{sel} selected"));
            do_preview = ui
                .add_enabled(sel > 0 && self.busy.is_none(), egui::Button::new("Preview"))
                .clicked();
            do_execute = ui
                .add_enabled(
                    sel > 0 && self.busy.is_none(),
                    egui::Button::new("Execute..."),
                )
                .clicked();
        });
        if select_all {
            for (on, a) in &mut self.plan_rows {
                *on = matches!(a, Action::Move { .. });
            }
        }
        if select_none {
            for (on, _) in &mut self.plan_rows {
                *on = false;
            }
        }
        if do_preview {
            let plan = self.selected_plan();
            self.spawn("Previewing...", Job::Preview { plan, cfg: self.cfg.clone() });
        }
        if do_execute {
            self.confirm = Some(Confirm::Execute {
                plan: self.selected_plan(),
                deletes: false,
            });
        }
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .column(Column::exact(30.))
            .column(Column::exact(55.))
            .column(Column::initial(300.).resizable(true))
            .column(Column::initial(300.).resizable(true))
            .column(Column::remainder())
            .header(22., |mut h| {
                h.col(|ui| {
                    ui.strong("On");
                });
                h.col(|ui| {
                    ui.strong("Op");
                });
                h.col(|ui| {
                    ui.strong("Source");
                });
                h.col(|ui| {
                    ui.strong("Destination / reason");
                });
                h.col(|ui| {
                    ui.strong("Rule");
                });
            })
            .body(|mut b| {
                for (on, action) in &mut self.plan_rows {
                    b.row(20., |mut r| match action {
                        Action::Move { src, dst, rule } => {
                            r.col(|ui| {
                                ui.checkbox(on, "");
                            });
                            r.col(|ui| {
                                ui.label("MOVE");
                            });
                            r.col(|ui| {
                                ui.label(src.display().to_string());
                            });
                            r.col(|ui| {
                                ui.label(dst.display().to_string());
                            });
                            r.col(|ui| {
                                ui.label(rule.as_str());
                            });
                        }
                        Action::Skip { src, reason } => {
                            r.col(|ui| {
                                ui.add_enabled(false, egui::Checkbox::new(on, ""));
                            });
                            r.col(|ui| {
                                ui.label("SKIP");
                            });
                            r.col(|ui| {
                                ui.label(src.display().to_string());
                            });
                            r.col(|ui| {
                                ui.label(reason.as_str());
                            });
                            r.col(|ui| {
                                ui.label("");
                            });
                        }
                        Action::Delete { path, reason, .. } => {
                            r.col(|ui| {
                                ui.checkbox(on, "");
                            });
                            r.col(|ui| {
                                ui.label("DELETE");
                            });
                            r.col(|ui| {
                                ui.label(path.display().to_string());
                            });
                            r.col(|ui| {
                                ui.label(reason.as_str());
                            });
                            r.col(|ui| {
                                ui.label("");
                            });
                        }
                    });
                }
            });
        if let Some(rep) = &self.preview {
            ui.separator();
            ui.strong("Preview (conflicts resolved):");
            egui::ScrollArea::vertical()
                .max_height(160.)
                .show(ui, |ui| {
                    for (s, d) in &rep.moves {
                        ui.label(format!("MOVE {} -> {}", s.display(), d.display()));
                    }
                    for p in &rep.recycled {
                        ui.colored_label(AMBER, format!("RECYCLE {}", p.display()));
                    }
                    for (p, r) in &rep.skipped {
                        ui.label(format!("SKIP {} ({r})", p.display()));
                    }
                    for (p, e) in &rep.errors {
                        ui.colored_label(CORAL, format!("ERROR {} ({e})", p.display()));
                    }
                });
        }
    }

    fn cleanup_tab(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.);
        self.root_row(ui, BrowseTarget::CleanupRoot);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.busy.is_none(), egui::Button::new("Suggest"))
                .clicked()
            {
                self.spawn(
                    "Analyzing...",
                    Job::Suggest {
                        root: PathBuf::from(self.cleanup_root.trim()),
                        cfg: self.cfg.clone(),
                        data_dir: self.data_dir.clone(),
                        config_path: self.config_path.clone(),
                    },
                );
            }
            ui.label("Suggestions only. Nothing is deleted without your selection + confirmation.");
        });
        ui.separator();
        if self.sugg_rows.is_empty() {
            ui.label("No suggestions yet. Pick a folder and Suggest.");
            for n in &self.sugg_notes {
                ui.colored_label(AMBER, format!("note: {n}"));
            }
            return;
        }
        let mut sel_high = false;
        let mut sel_none = false;
        let mut sel_all = false;
        let mut do_recycle = false;
        ui.horizontal(|ui| {
            sel_high = ui.button("Select high confidence").clicked();
            sel_all = ui.button("Select all").clicked();
            sel_none = ui.button("Select none").clicked();
            let selected: Vec<&Suggestion> = self
                .sugg_rows
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, s)| s)
                .collect();
            let bytes: u64 = selected.iter().map(|s| s.size).sum();
            ui.label(format!(
                "{} selected, {}",
                selected.len(),
                human_bytes(bytes)
            ));
            do_recycle = ui
                .add_enabled(
                    !selected.is_empty() && self.busy.is_none(),
                    egui::Button::new("Recycle selected..."),
                )
                .clicked();
        });
        if sel_high {
            for (on, s) in &mut self.sugg_rows {
                *on = s.confidence == Confidence::High;
            }
        }
        if sel_all {
            for (on, _) in &mut self.sugg_rows {
                *on = true;
            }
        }
        if sel_none {
            for (on, _) in &mut self.sugg_rows {
                *on = false;
            }
        }
        if do_recycle {
            self.confirm = Some(Confirm::Execute {
                plan: self.selected_delete_plan(),
                deletes: true,
            });
        }
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .column(Column::exact(30.))
            .column(Column::exact(90.))
            .column(Column::initial(320.).resizable(true))
            .column(Column::exact(80.))
            .column(Column::exact(70.))
            .column(Column::remainder())
            .header(22., |mut h| {
                h.col(|ui| {
                    ui.strong("On");
                });
                h.col(|ui| {
                    ui.strong("Kind");
                });
                h.col(|ui| {
                    ui.strong("Path");
                });
                h.col(|ui| {
                    ui.strong("Size");
                });
                h.col(|ui| {
                    ui.strong("Conf.");
                });
                h.col(|ui| {
                    ui.strong("Reason");
                });
            })
            .body(|mut b| {
                for (on, s) in &mut self.sugg_rows {
                    b.row(20., |mut r| {
                        r.col(|ui| {
                            ui.checkbox(on, "");
                        });
                        r.col(|ui| {
                            ui.label(kind_label(s.kind));
                        });
                        r.col(|ui| {
                            ui.label(s.path.display().to_string());
                        });
                        r.col(|ui| {
                            ui.label(human_bytes(s.size));
                        });
                        r.col(|ui| {
                            let c = match s.confidence {
                                Confidence::High => TEAL,
                                Confidence::Medium => AMBER,
                                Confidence::Low => CORAL,
                            };
                            ui.colored_label(c, conf_label(s.confidence));
                        });
                        r.col(|ui| {
                            ui.label(s.reason.as_str());
                        });
                    });
                }
            });
        for n in &self.sugg_notes {
            ui.colored_label(AMBER, format!("note: {n}"));
        }
    }

    fn rules_tab(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.);
        ui.horizontal(|ui| {
            if ui.button("Add rule").clicked() {
                self.drafts.push(RuleDraft {
                    name: "New rule".into(),
                    destination: "New".into(),
                    ..Default::default()
                });
            }
            if ui.button("Save rules").clicked() {
                self.save_rules();
            }
            if ui.button("Reload from disk").clicked() {
                if let Ok(c) = Config::load(&self.config_path) {
                    self.cfg = c;
                    self.drafts = self.cfg.rules.iter().map(helpers::rule_to_draft).collect();
                    self.rules_error = None;
                }
            }
            if let Some(e) = &self.rules_error {
                ui.colored_label(CORAL, e);
            }
        });
        ui.label(format!("config: {}", self.config_path.display()));
        ui.separator();
        egui::CollapsingHeader::new("Settings")
            .default_open(false)
            .show(ui, |ui| {
                ui.checkbox(&mut self.cfg.settings.include_hidden, "Include hidden files");
                ui.checkbox(&mut self.cfg.settings.include_system, "Include system files");
                ui.checkbox(
                    &mut self.cfg.settings.protect_system,
                    "Protect system paths (Windows, Program Files, AppData)",
                );
                ui.label("Extra protected folders:");
                let mut rm = None;
                for (i, p) in self.cfg.settings.extra_protected.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(p.display().to_string());
                        if ui.button("Remove").clicked() {
                            rm = Some(i);
                        }
                    });
                }
                if let Some(i) = rm {
                    self.cfg.settings.extra_protected.remove(i);
                }
                ui.horizontal(|ui| {
                    ui.label("Add:");
                    ui.add_sized(
                        [360., 24.],
                        egui::TextEdit::singleline(&mut self.watch_add),
                    );
                    ui.label("(use Watch tab browse, then copy path)");
                });
                if ui.button("Save settings").clicked() {
                    match self.save_cfg() {
                        Ok(()) => self.status = Some(("settings saved".into(), false)),
                        Err(e) => self.status = Some((e, true)),
                    }
                }
            });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let len = self.drafts.len();
            let mut swap = None;
            let mut remove = None;
            for i in 0..len {
                let header = format!(
                    "{}. {}  ->  {}",
                    i + 1,
                    self.drafts[i].name,
                    self.drafts[i].destination
                );
                egui::CollapsingHeader::new(header)
                    .id_salt(i)
                    .show(ui, |ui| {
                        let d = &mut self.drafts[i];
                        ui.horizontal(|ui| {
                            ui.label("Name:");
                            ui.text_edit_singleline(&mut d.name);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Extensions (comma-separated):");
                            ui.text_edit_singleline(&mut d.extensions);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Destination folder ({year}/{month} allowed):");
                            ui.text_edit_singleline(&mut d.destination);
                        });
                        egui::CollapsingHeader::new("Conditions (all must match)")
                            .id_salt(1000 + i)
                            .show(ui, |ui| {
                                egui::Grid::new(format!("cond{i}")).show(ui, |ui| {
                                    ui.label("Filename glob:");
                                    ui.text_edit_singleline(&mut d.name_glob);
                                    ui.end_row();
                                    ui.label("Filename regex:");
                                    ui.text_edit_singleline(&mut d.name_regex);
                                    ui.end_row();
                                    ui.label("Min size (bytes):");
                                    ui.text_edit_singleline(&mut d.min_size);
                                    ui.end_row();
                                    ui.label("Max size (bytes):");
                                    ui.text_edit_singleline(&mut d.max_size);
                                    ui.end_row();
                                    ui.label("Modified after (YYYY-MM-DD):");
                                    ui.text_edit_singleline(&mut d.modified_after);
                                    ui.end_row();
                                    ui.label("Modified before:");
                                    ui.text_edit_singleline(&mut d.modified_before);
                                    ui.end_row();
                                    ui.label("Created after:");
                                    ui.text_edit_singleline(&mut d.created_after);
                                    ui.end_row();
                                    ui.label("Created before:");
                                    ui.text_edit_singleline(&mut d.created_before);
                                    ui.end_row();
                                    ui.label("Source under folder:");
                                    ui.text_edit_singleline(&mut d.source_under);
                                    ui.end_row();
                                });
                            });
                        ui.horizontal(|ui| {
                            if i > 0 && ui.button("Up").clicked() {
                                swap = Some((i, i - 1));
                            }
                            if i + 1 < len && ui.button("Down").clicked() {
                                swap = Some((i, i + 1));
                            }
                            if ui.button("Delete rule").clicked() {
                                remove = Some(i);
                            }
                        });
                    });
            }
            if let Some((a, b)) = swap {
                self.drafts.swap(a, b);
            }
            if let Some(i) = remove {
                self.drafts.remove(i);
            }
        });
    }

    fn history_tab(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.);
        ui.horizontal(|ui| {
            if ui.button("Refresh").clicked() {
                self.refresh_history();
            }
            ui.label(format!("{} runs", self.history.len()));
        });
        ui.separator();
        let mut undo_req: Option<PathBuf> = None;
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .column(Column::exact(140.))
            .column(Column::exact(170.))
            .column(Column::exact(120.))
            .column(Column::exact(55.))
            .column(Column::remainder())
            .column(Column::exact(80.))
            .header(22., |mut h| {
                h.col(|ui| {
                    ui.strong("Run");
                });
                h.col(|ui| {
                    ui.strong("Started (UTC)");
                });
                h.col(|ui| {
                    ui.strong("Status");
                });
                h.col(|ui| {
                    ui.strong("Moves");
                });
                h.col(|ui| {
                    ui.strong("Root");
                });
                h.col(|ui| {
                    ui.strong("Action");
                });
            })
            .body(|mut b| {
                for info in &self.history {
                    b.row(22., |mut r| {
                        r.col(|ui| {
                            ui.label(info.id.as_str());
                        });
                        r.col(|ui| {
                            ui.label(info.started.as_str());
                        });
                        r.col(|ui| {
                            ui.label(info.status.as_str());
                        });
                        r.col(|ui| {
                            ui.label(info.moves.to_string());
                        });
                        r.col(|ui| {
                            ui.label(info.root.as_str());
                        });
                        r.col(|ui| {
                            if ui
                                .add_enabled(
                                    !info.undone && info.status.starts_with("completed"),
                                    egui::Button::new("Undo..."),
                                )
                                .clicked()
                            {
                                undo_req = Some(info.journal.clone());
                            }
                        });
                    });
                }
            });
        if let Some(journal) = undo_req {
            self.spawn(
                "Preparing undo...",
                Job::UndoPreview {
                    journal,
                    cfg: self.cfg.clone(),
                },
            );
        }
    }

    fn watch_tab(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.);
        ui.checkbox(
            &mut self.watch_cfg.enabled,
            "Enable watch mode (auto-organize without preview)",
        );
        ui.horizontal(|ui| {
            ui.label("Debounce (seconds of quiet before organizing):");
            ui.add(egui::Slider::new(&mut self.watch_cfg.debounce_secs, 1..=60));
        });
        ui.separator();
        ui.strong("Watched folders:");
        let mut rm = None;
        for (i, f) in self.watch_cfg.folders.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(f.display().to_string());
                if ui.button("Remove").clicked() {
                    rm = Some(i);
                }
            });
        }
        if let Some(i) = rm {
            self.watch_cfg.folders.remove(i);
        }
        ui.horizontal(|ui| {
            ui.add_sized(
                [380., 24.],
                egui::TextEdit::singleline(&mut self.watch_add),
            );
            if ui.button("Add").clicked() {
                let p = PathBuf::from(self.watch_add.trim());
                if !self.watch_add.trim().is_empty() && !self.watch_cfg.folders.contains(&p) {
                    self.watch_cfg.folders.push(p);
                    self.watch_add.clear();
                }
            }
            if ui.button("Browse...").clicked() {
                self.browse_target = BrowseTarget::WatchFolder;
                self.spawn("Browsing...", Job::Browse);
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Apply watch settings").clicked() {
                self.save_watch();
                self.reconcile_watch();
                self.status = Some((
                    format!("watch: {} active", self.watch_handles.len()),
                    false,
                ));
            }
            ui.label(format!("active watchers: {}", self.watch_handles.len()));
        });
        ui.colored_label(
            AMBER,
            "Watch runs move files automatically (no preview). Never deletes. Every run is journaled; undo from History.",
        );
        ui.separator();
        ui.strong("Watch log:");
        egui::ScrollArea::vertical()
            .max_height(220.)
            .show(ui, |ui| {
                for line in self.watch_log.iter().rev() {
                    ui.label(line);
                }
            });
    }

    fn confirm_window(&mut self, ctx: &egui::Context, c: Confirm) -> Option<Confirm> {
        let title = match &c {
            Confirm::Execute { deletes, .. } => {
                if *deletes {
                    "Confirm cleanup"
                } else {
                    "Confirm organize"
                }
            }
            Confirm::Undo { .. } => "Confirm undo",
        };
        let mut open = true;
        let mut decision: Option<&str> = None;
        let watching = self.watch_active();
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                match &c {
                    Confirm::Execute { plan, deletes } => {
                        if *deletes {
                            ui.label(format!(
                                "Recycle {} items? They go to the Recycle Bin, never permanent delete.",
                                plan.actions.len()
                            ));
                        } else {
                            ui.label(format!("Move {} files?", plan.actions.len()));
                        }
                        ui.label("A journal is written; undo is available in the History tab.");
                    }
                    Confirm::Undo { report, .. } => {
                        ui.label(format!("Reverse {} moves.", report.reversed.len()));
                        if watching {
                            ui.colored_label(
                                AMBER,
                                "Watch mode is active: files restored into a watched folder will be organized again right away. Turn watch off first if that is not what you want.",
                            );
                        }
                        if !report.manual_restore.is_empty() {
                            ui.colored_label(
                                AMBER,
                                format!(
                                    "{} recycled files need MANUAL restore from the Recycle Bin:",
                                    report.manual_restore.len()
                                ),
                            );
                            egui::ScrollArea::vertical()
                                .max_height(120.)
                                .show(ui, |ui| {
                                    for p in &report.manual_restore {
                                        ui.label(p.display().to_string());
                                    }
                                });
                        }
                        for (p, r) in &report.skipped {
                            ui.label(format!("SKIP {} ({r})", p.display()));
                        }
                    }
                }
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    if ui.button("Yes, proceed").clicked() {
                        decision = Some("go");
                    }
                    if ui.button("Cancel").clicked() {
                        decision = Some("cancel");
                    }
                });
            });
        match decision {
            Some("go") => {
                match c {
                    Confirm::Execute { plan, deletes } => {
                        let label = if deletes { "Recycling..." } else { "Executing..." };
                        self.spawn(
                            label,
                            Job::Execute {
                                plan,
                                cfg: self.cfg.clone(),
                                data_dir: self.data_dir.clone(),
                            },
                        );
                    }
                    Confirm::Undo { journal, .. } => {
                        self.spawn(
                            "Undoing...",
                            Job::UndoApply {
                                journal,
                                cfg: self.cfg.clone(),
                            },
                        );
                    }
                }
                None
            }
            Some("cancel") => None,
            _ => {
                if open {
                    Some(c)
                } else {
                    None
                }
            }
        }
    }
}

fn load_watch(data_dir: &Path) -> WatchSettings {
    let path = data_dir.join("watch.toml");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

fn conflict_label(c: ConflictPolicy) -> &'static str {
    match c {
        ConflictPolicy::Skip => "skip",
        ConflictPolicy::Rename => "rename",
        ConflictPolicy::OverwriteIfNewer => "overwrite if newer",
    }
}

fn kind_label(k: SuggestionKind) -> &'static str {
    match k {
        SuggestionKind::Duplicate => "duplicate",
        SuggestionKind::ZeroByte => "zero-byte",
        SuggestionKind::TempLeftover => "temp",
        SuggestionKind::EmptyFolder => "empty folder",
        SuggestionKind::LargeCold => "large cold",
        SuggestionKind::OldInstaller => "old installer",
    }
}

fn conf_label(c: Confidence) -> &'static str {
    match c {
        Confidence::High => "high",
        Confidence::Medium => "medium",
        Confidence::Low => "low",
    }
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
