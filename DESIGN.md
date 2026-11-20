# Folder Organizer - Design (confirmed 2026-11-19)

> **Status (2026-11-20):** Engine, CLI and desktop UI v2 are implemented. The desktop
> UI is the Tauri v2 app in `crates/organizer-desktop` with the vanilla frontend in
> `ui/`. The confirmed UI brief is [`docs/design/2026-11-19-desktop-ui.md`](docs/design/2026-11-19-desktop-ui.md)
> and the plan is [`docs/plans/2026-11-19-desktop-ui.md`](docs/plans/2026-11-19-desktop-ui.md).
> The earlier egui app is superseded and removed.

## Understanding summary
- Windows file organizer + cleanup suggester. Rust core library, CLI, and a Tauri v2
  desktop UI (the earlier egui phase-3 app was superseded; the core stays UI-agnostic).
- Single portable .exe. Dry-run by default everywhere. Deletions only to Recycle Bin, suggest-only cleanup.
- Two-phase contract: scan -> editable Plan (TOML/JSON) -> execute with per-action re-validation.
- Full undo of moves via append-only JSONL journal. Deletion undo = manual Recycle Bin restore list (no reliable programmatic bin-restore API).
- Non-goals: permanent delete, built-in scheduler daemon, cross-platform promise, telemetry/network.

## Assumptions (confirmed by user)
- Scale <= ~500k files per scan. "Organize" = move, not copy.
- Default conflict policy = rename `file (1).ext`.
- Config/journal portable-first: next to exe (`data/`), fallback `%LOCALAPPDATA%\FolderOrganizer`.
- Windows 10 1607+ / 11, x86_64 MSVC toolchain.

## Decision log
| Decision | Alternatives | Why |
|---|---|---|
| egui GUI (phase 3) | Tauri, Slint, CLI-only | One language, truly self-contained exe, table-centric utility UI, lowest maintenance (superseded in 2026-11-19) |
| Tauri v2 desktop UI (2026-11-19) | egui (phase 3), Slint | A confirmed visual brief, one portable exe with WebView2, file-type catalog and journal analytics; the engine stays UI-agnostic. The egui app is retired after parity. |
| CLI-first MVP | GUI in MVP | Engine must be headless-testable; fastest safe deliverable |
| JSONL journal per run | SQLite, single log | Append-only, crash-safe, trivial reverse replay |
| Recycle Bin + manual restore list | App quarantine folder | Matches user requirement; bin restore has no reliable API |
| Task Scheduler integration (phase 3) | Built-in scheduler | YAGNI; OS already does this |
| Rename default conflict | Skip default | Non-destructive, no silent data loss |
| std MetadataExt for file attrs | windows-rs in MVP | FindFirstFile attrs cover reparse/cloud/hidden/system; fewer deps. windows-rs arrives if phase 2 needs it |
| embed-manifest longPathAware in CLI build.rs | winresource/rc.exe | Pure Rust, no SDK rc.exe dependency; must live in bin crate (lib link-args do not propagate) |
| notify 6 + debounce for watch mode | ReadDirectoryChangesW direct | Cross-platform API, sane event model; debounce coalesces editor/AV bursts |
| Watch = move-only by construction | Watch with delete suggestions | plan::build never emits Delete; watch can therefore never recycle anything unattended |
| schtasks /TR string builder | windows-rs Task Scheduler COM | Testable pure function, no COM plumbing; quoting unit-tested for spaces |
| Tray close = hide while watching | Always exit on close | Watch mode is useless if closing the window stops it; Quit stays explicit |

## Safety model
- Protected roots: windir, Program Files (both), ProgramData, %USERPROFILE%\AppData, user extra_protected. Prefix match on canonicalized paths (nearest-existing-ancestor canonicalization for not-yet-created destinations).
- Reparse points (junctions/symlinks): never descended, never moved. walkdir follow_links(false) is NOT enough for junctions; explicit FILE_ATTRIBUTE_REPARSE_POINT filter.
- Cloud placeholders (OFFLINE / RECALL_ON_OPEN / RECALL_ON_DATA_ACCESS): metadata only, never opened, never hashed. Skipped with reason.
- Hidden/system files skipped by default (configurable). Reserved device names skipped. Locked/read-only failures become reported skips/errors, never panics.
- Long paths: longPathAware manifest + `\\?\` verbatim helper for paths > 240 chars.
- Cross-volume move: rename -> on ERROR_NOT_SAME_DEVICE: copy to `.organizer-part` temp, blake3 verify both, rename temp into place, delete source. If source delete fails, remove the new copy and report error (state unchanged).
- Overwrite-if-newer: existing destination goes to Recycle Bin FIRST (journaled), then move. Only when source mtime strictly newer.
- Execute re-validates every plan action at run time (TOCTOU mitigation). The plan is not a trust boundary: preview/execute recompile the current rules, require sources and cleanup targets under the plan root, and require destinations to match what the matching rule renders.
- Intra-plan destination collisions tracked with a claimed-paths set so dry-run preview matches real execution.
- Watch mode: opt-in per folder, persisted in `data/watch.toml`; saved watch mode resumes on launch; debounced; move-only by construction (no Delete actions can be produced); `extra_protected` is re-read at the start of every pass so saved exclusions cannot go stale; events under data/config/excluded paths are ignored; one journal per non-empty run.

## Architecture
```
organizer-core (lib): config -> rules -> scan -> plan -> execute -> journal -> undo,
                      plus cleanup, watch, analytics and the embedded catalog
organizer-cli  (bin): clap wrapper, dry-run default, --apply to execute
organizer-desktop (bin): Tauri v2 shell, command layer, tray, single instance
ui/ (static): vanilla HTML/CSS/JS screens, charts, tokens and bundled fonts
```

## Phases
1. MVP: config, rules (ext/glob/regex/size/date/source conditions, {year}/{month} tokens), scan+safety, plan/dry-run, execute (skip/rename/overwrite-if-newer), journal+undo, CLI, tests.
2. Cleanup suggestions: duplicates (size -> partial hash -> blake3, rayon), junk, stale, old installers; trash integration for confirmed cleanups.
3. egui GUI + tray/watch (notify, opt-in) + Task Scheduler verb. (Historical; superseded by phase 5.) DONE: GUI tabs (organize plan editor with per-row selection and preview, cleanup suggestions with confidence/selection and recycle confirmation, rules editor validated by compiling, history with undo preview, watch settings + log), tray hide-on-close while watching, watch engine with debounce + data-dir retrigger guard, CLI `watch` and `schedule add/remove/list`.
4. Polish: treemap, context-menu verb, rules import/export, optional installer.
5. Desktop UI v2: Tauri v2 shell, file-type catalog, journal analytics dashboard.
   DONE (2026-11-20). See `docs/design/2026-11-19-desktop-ui.md`; the egui app is
   superseded and removed (2026-11-20).
