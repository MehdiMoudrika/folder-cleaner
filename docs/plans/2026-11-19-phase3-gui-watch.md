# Phase 3 GUI + Watch Implementation Plan

> STATUS 2026-11-19: PHASE 3 COMPLETE. Tasks 1-4 done. cargo test --workspace: 84/84 green
> (core 74 incl. 5 watch, cli 4, gui 6). GUI verified by launching debug + release builds and
> driving real clicks: plan table + preview, cleanup suggestions (12 found) + recycle confirm,
> rules save (config written), history + undo (1 reversed), watch arm -> file auto-moved ->
> close-to-tray still organizing -> disable -> clean exit. Rulings: (1) watch events arrive on a
> plain thread, so the UI needs a 400 ms repaint tick while watchers are active (found in live
> test: log lagged until input); (2) closing the window while watching hides to tray instead of
> exiting; (3) undo dialog warns that a watched folder will re-organize restored files.

> REQUIRED SUB-SKILL: superpowers:executing-plans + test-driven-development (inline).

**Goal:** egui GUI (plan editor, cleanup view, rules editor, history/undo, watch tab + tray) over the same core; opt-in journaled watch mode; Task Scheduler integration via CLI.

**Architecture:** organizer-gui bin (eframe 0.31 + egui_extras + rfd + tray-icon). Worker threads per job with std mpsc + ctx.request_repaint; UI never blocks. Core gains watch module (notify 6, debounce, organize_once = scan->plan->execute, Move-only by construction, journal per non-empty run). CLI gains watch + schedule (schtasks arg builders unit-tested; no task created in smoke without user consent).

**Spec:** DESIGN.md phase 3.

## Global Constraints
- Watch mode: explicit opt-in per folder, never deletes (plan::build emits no Delete), journaled, protected/cloud/reparse rules identical to manual runs.
- GUI execute/delete/undo always behind confirm dialogs; dry-run preview available.
- Tray: close-with-watch hides to tray; Quit stops watches. No emojis; teal/amber/coral palette (no purple).
- Single portable exe per binary; GUI exe self-contained (no WebView2).

## Review Focus
1. Watch retrigger loop: journal/data writes inside watched root must not retrigger organize (filter data_dir paths).
2. Watch debounce: burst of events -> one organize run (test: create 3 files quickly, expect single Organized with 3 moves).
3. Stop responsiveness: WatchHandle::stop joins <= ~300ms poll loop.
4. GUI worker panic must not kill UI: catch_unwind in worker -> Msg::Error.
5. schtasks quoting: paths with spaces survive /TR argument construction (unit test).

## Tasks
### Task 1: core watch (tests/watch.rs first)
organize_once moves+journals, second call no-op no journal; watch auto-organizes new file (debounce 300ms, 20s budget); burst coalescing; watch never deletes .tmp; WatchSettings serde roundtrip. Interfaces: WatchSettings{enabled,folders,debounce_secs=5}, WatchEvent{Started,Organized{root,run_id,moves},Error,Stopped}, organize_once(root,&Config,data_dir)->Result<(String,usize)>, spawn(root,Config,data_dir,Duration,Sender<WatchEvent>)->Result<WatchHandle{stop}>.
### Task 2: CLI watch + schedule
watch ROOT [--debounce-secs]; schedule add ROOT --time HH:MM / remove ROOT / list. Pure builders task_name(root), create_args/remove_args unit-tested incl. spaces. Smoke: schedule list read-only only.
### Task 3: organizer-gui
Files: main.rs, app.rs, worker.rs, tray.rs, icon.rs. Tabs: Organize/Cleanup/Rules/History/Watch. Helpers unit-tested (extensions parse/format, rows->Plan). Verify: build + launch + screen capture read-back + clean kill; cargo test --workspace green.
### Task 4: docs + release + commit
README phase 3, DESIGN status, release builds both exes.
