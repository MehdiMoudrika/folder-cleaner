# Folder Organizer - Design (confirmed 2026-11-19)

## Understanding summary
- Windows file organizer + cleanup suggester. Rust core library, CLI MVP, egui GUI in phase 3.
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
| egui GUI (phase 3) | Tauri, Slint, CLI-only | One language, truly self-contained exe, table-centric utility UI, lowest maintenance |
| CLI-first MVP | GUI in MVP | Engine must be headless-testable; fastest safe deliverable |
| JSONL journal per run | SQLite, single log | Append-only, crash-safe, trivial reverse replay |
| Recycle Bin + manual restore list | App quarantine folder | Matches user requirement; bin restore has no reliable API |
| Task Scheduler integration (phase 3) | Built-in scheduler | YAGNI; OS already does this |
| Rename default conflict | Skip default | Non-destructive, no silent data loss |
| std MetadataExt for file attrs | windows-rs in MVP | FindFirstFile attrs cover reparse/cloud/hidden/system; fewer deps. windows-rs arrives if phase 2 needs it |
| embed-manifest longPathAware in CLI build.rs | winresource/rc.exe | Pure Rust, no SDK rc.exe dependency; must live in bin crate (lib link-args do not propagate) |

## Safety model
- Protected roots: windir, Program Files (both), ProgramData, %USERPROFILE%\AppData, user extra_protected. Prefix match on canonicalized paths (nearest-existing-ancestor canonicalization for not-yet-created destinations).
- Reparse points (junctions/symlinks): never descended, never moved. walkdir follow_links(false) is NOT enough for junctions; explicit FILE_ATTRIBUTE_REPARSE_POINT filter.
- Cloud placeholders (OFFLINE / RECALL_ON_OPEN / RECALL_ON_DATA_ACCESS): metadata only, never opened, never hashed. Skipped with reason.
- Hidden/system files skipped by default (configurable). Reserved device names skipped. Locked/read-only failures become reported skips/errors, never panics.
- Long paths: longPathAware manifest + `\\?\` verbatim helper for paths > 240 chars.
- Cross-volume move: rename -> on ERROR_NOT_SAME_DEVICE: copy to `.organizer-part` temp, blake3 verify both, rename temp into place, delete source. If source delete fails, remove the new copy and report error (state unchanged).
- Overwrite-if-newer: existing destination goes to Recycle Bin FIRST (journaled), then move. Only when source mtime strictly newer.
- Execute re-validates every plan action at run time (TOCTOU mitigation). Plan is a proposal, not a trust boundary.
- Intra-plan destination collisions tracked with a claimed-paths set so dry-run preview matches real execution.

## Architecture
```
organizer-core (lib): config -> rules -> scan -> plan -> execute -> journal -> undo
organizer-cli  (bin): clap wrapper, dry-run default, --apply to execute
organizer-gui  (bin, phase 3): eframe/egui over the same core
```

## Phases
1. MVP: config, rules (ext/glob/regex/size/date/source conditions, {year}/{month} tokens), scan+safety, plan/dry-run, execute (skip/rename/overwrite-if-newer), journal+undo, CLI, tests.
2. Cleanup suggestions: duplicates (size -> partial hash -> blake3, rayon), junk, stale, old installers; trash integration for confirmed cleanups.
3. egui GUI + tray/watch (notify, opt-in) + Task Scheduler verb.
4. Polish: treemap, context-menu verb, rules import/export, optional installer.
