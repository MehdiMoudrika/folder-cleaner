# Folder Organizer

Safe, rule-based file organizer for Windows. Rust core library + CLI + desktop GUI (egui).
Dry-run by default. Full undo of moves. Deletions only ever go to the Recycle Bin.

## Safety model (non-negotiables)

- Nothing changes without `--apply`. Every run is previewed first.
- Protected paths are refused in scan, config validation, AND execute:
  Windows, Program Files (both), ProgramData, `%USERPROFILE%\AppData`
  (this includes `AppData\Local\Temp`), plus your `extra_protected` list.
- Junctions/symlinks are never descended and never moved.
- OneDrive/cloud placeholders are never opened (no mass hydration); they are
  reported as skipped.
- Hidden/system files and reserved device names (CON, NUL, COM1...) are skipped.
- Locked/read-only files become reported errors/skips, never crashes.
- Long paths (>260 chars) work via a longPathAware manifest + verbatim fallback.
- Cross-volume moves: copy, BLAKE3-verify, then delete source. If the source
  cannot be deleted, the copy is removed and nothing changed.
- Overwrite-if-newer sends the old destination to the Recycle Bin FIRST.
- Every operation is journaled (JSONL, flushed per op). `undo` reverses a whole
  run. Undo never overwrites: reoccupied source paths get a rename-back.

## Build

Requires Rust (MSVC toolchain) and VS Build Tools with the C++ workload.

```powershell
winget install Rustlang.Rustup     # or https://rustup.rs
cargo build --release
# portable exes:
#   target\release\organizer.exe      (~4 MB) CLI
#   target\release\organizer-gui.exe  (~8 MB) GUI, no WebView2 needed
```

## Quick start

```powershell
organizer init                          # write default organizer.toml
organizer plan C:\Users\me\Downloads    # scan + show plan, change nothing
organizer run C:\Users\me\Downloads     # dry-run preview (default)
organizer run C:\Users\me\Downloads --apply
organizer history
organizer undo 20261119-184143          # preview the reversal
organizer undo 20261119-184143 --apply
organizer rules                         # show effective rules
```

Cleanup suggestions (phase 2, suggest-only):

```powershell
organizer suggest C:\Users\me\Downloads                 # all categories
organizer suggest C:\Users\me\Downloads --kind duplicates
organizer suggest C:\Users\me\Downloads --out cleanup.toml
# edit cleanup.toml: delete the lines you do NOT want recycled
organizer run C:\Users\me\Downloads --plan cleanup.toml            # preview
organizer run C:\Users\me\Downloads --plan cleanup.toml --apply    # Recycle Bin only
organizer undo <RUN_ID>                                  # lists bin restores
```

Categories: duplicates (size -> partial hash -> full BLAKE3, parallel; one copy
of each group kept; hardlink twins are not duplicates), temp/leftover files
(.tmp/.bak/.old/~$*/.crdownload/.partial/.organizer-part), zero-byte files,
empty folders (nested collapse, deepest first), old installers in Downloads
(low-confidence heuristic), large cold files (low confidence: NTFS last-access
is often stale). Every suggestion shows reason, size, dates, confidence, and
the report shows potential savings. Nothing is ever auto-deleted.

Save and edit a plan between phases:

```powershell
organizer plan C:\Users\me\Downloads --out plan.toml
# edit plan.toml (remove actions, change destinations)
organizer run C:\Users\me\Downloads --plan plan.toml --apply
```

## GUI (phase 3)

`organizer-gui.exe` is a single portable binary (egui; no WebView2, no runtime install).

- Organize: pick a folder, Scan, untick anything you do not want, Preview (re-validates
  and shows conflict-resolved destinations), then Execute... behind a confirm dialog.
- Cleanup: Suggest, review kind/path/size/confidence/reason, select, Recycle selected...
  (confirm dialog; Recycle Bin only, never permanent delete).
- Rules: add/remove/reorder rules, edit conditions and settings. Save compiles the rule
  set first, so a broken regex or glob is reported instead of written.
- History: every run with status and move count; Undo... previews the reversal first.
- Watch: opt-in auto-organize (below).

## Watch mode (opt-in)

```powershell
organizer watch C:\Users\me\Downloads --debounce-secs 5    # Ctrl+C to stop
```

- Filesystem events are debounced: a burst of writes produces one organize run.
- Watch runs only ever MOVE files, apply the same safety policy, and journal every
  non-empty run, so `organizer undo <RUN_ID>` works as usual.
- Writes inside the journal/data folder never retrigger a run.
- In the GUI, watch settings persist to `data/watch.toml` and re-arm on next launch.
  Closing the window while watching hides to the tray and keeps organizing; use the
  tray menu (Open / Quit) to return or exit.

## Scheduled runs (Task Scheduler)

```powershell
organizer schedule add C:\Users\me\Downloads --time 09:30
organizer schedule list
organizer schedule remove C:\Users\me\Downloads
```

Creates a daily `FolderOrganizer\<folder>-<hash>` task running
`organizer run <folder> --apply`. `schedule list` only queries, never writes.

Config and journals live in `data/` next to the exe when writable (portable),
else `%LOCALAPPDATA%\FolderOrganizer`. Override with `--config` / `--data-dir`.

## Config (TOML)

```toml
[settings]
conflict = "rename"            # skip | rename | overwrite_if_newer
protect_system = true
include_hidden = false
include_system = false
extra_protected = ["C:\\Users\\me\\Important"]
exclude_globs = ["*.part", "~$*"]

[cleanup]
duplicates_min_size = 4096        # bytes; smaller files never deduped
large_file_min_size = 104857600   # 100 MiB
cold_days = 180
installer_age_days = 90

[[rules]]
name = "Executables"
extensions = ["exe", "msi"]
destination = "Executables"

[[rules]]
name = "Big cold videos"
extensions = ["mp4", "mkv"]
min_size = 104857600           # bytes, inclusive
modified_before = "2025-01-01" # inclusive YYYY-MM-DD, local date
destination = "Archive/Videos/{year}/{month}"

[[rules]]
name = "Invoices"
name_glob = "invoice_*"
name_regex = '^invoice_\d{4}\.pdf$'
source_under = "C:\\Users\\me\\Downloads"
destination = "Documents/Invoices"
```

Rules are ordered, first match wins. All present conditions must match (AND).
Empty `extensions` + no conditions = catch-all. `{year}`/`{month}` tokens come
from the file's modified time. Destinations are folders, relative to the scan
root or absolute (absolute destinations under protected paths are rejected).

## Test safely on a throwaway folder first

```powershell
$t = "$env:USERPROFILE\Documents\organizer-throwaway"
New-Item -ItemType Directory -Force "$t\inbox" | Out-Null
Set-Content "$t\inbox\photo.jpg" "x"
Set-Content "$t\inbox\setup.exe" "x"
Set-Content "$t\inbox\notes.pdf" "x"
organizer --data-dir "$t\data" run "$t\inbox"            # preview
organizer --data-dir "$t\data" run "$t\inbox" --apply    # move
organizer --data-dir "$t\data" history
organizer --data-dir "$t\data" undo <RUN_ID> --apply     # restore
```

Do not point it at real data until the throwaway round-trip behaves as you
expect. Note: a throwaway folder under `AppData\Local\Temp` will be refused by
design (AppData is protected); use Documents or another non-protected location.

Automated suite: `cargo test --workspace` (84 tests: rules engine, conflict
handling, safety classification, junctions, long paths, journal, undo,
duplicates/hardlinks/locked files, junk, empty folders, stale heuristics,
recycle-only deletes, watch debounce/coalescing/never-delete, schtasks argument
building, GUI rule-draft round-trip).

## Known limitations (deliberate)

- Recycle Bin restore has no reliable Windows API: undo reverses moves
  automatically and lists recycled files for manual restore from the bin.
- Hardlink twins are collapsed via GetFileInformationByHandle (not reported
  as duplicates). Registry-based installer detection: later enhancement.
- Large-cold suggestions are low confidence: NTFS last-access updates are
  commonly disabled system-wide.
- Watch mode reacts to filesystem events only; it does not catch writes made
  while the app is closed (use `schedule` for that).
- Undoing a watch run while that folder is still watched will be re-organized
  by the next event; the undo dialog warns about this.
- Treemap, context-menu verb, rules import/export, installer: phase 4.
- `source_under` matching is case-sensitive on path components.

## Layout

```
crates/organizer-core   engine: config, rules, scan, safety, plan, execute, journal, undo, cleanup, watch
crates/organizer-cli    clap CLI (dry-run default), watch + schedule verbs
crates/organizer-gui    egui desktop app (plan editor, cleanup, rules, history, watch, tray)
DESIGN.md               confirmed design + decision log
docs/plans/             implementation plans
```
