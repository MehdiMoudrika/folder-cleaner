# Folder Organizer

Safe, rule-based file organizer for Windows. Rust engine + CLI + Tauri v2 desktop app.
Every change is previewed, moves are undoable, and deletions only ever go to the Recycle Bin.

## Safety model (non-negotiables)

- Nothing changes on disk until you confirm: the desktop app previews a plan and puts
  Execute behind a confirmation; the CLI needs `--apply`.
- Protected paths are refused in scan, config validation, AND execute:
  Windows, Program Files (both), ProgramData, `%USERPROFILE%\AppData`
  (this includes `AppData\Local\Temp`), plus your `extra_protected` list.
- Junctions/symlinks are never descended and never moved.
- OneDrive/cloud placeholders are never opened (no mass hydration); they are
  reported as skipped.
- Hidden/system files and reserved device names (CON, NUL, COM1...) are skipped by
  default.
- Locked/read-only files become reported errors/skips, never crashes.
- Long paths (>260 chars) work via a longPathAware manifest + verbatim fallback.
- Cross-volume moves: copy, BLAKE3-verify, then delete source. If the source
  cannot be deleted, the copy is removed and nothing changed.
- Overwrite-if-newer sends the old destination to the Recycle Bin FIRST.
- Excluded subfolders are pruned from Organize scans, Cleanup analysis and Watch
  passes, and refused by Execute; manage them in Rules → Safety and settings.
- Every operation is journaled (JSONL, flushed per op). Undo reverses a whole run
  of moves. Undo never overwrites: reoccupied source paths get a rename-back.
  Recycled items cannot be restored programmatically; undo lists them for manual
  restore from the bin.

## Build

Requires Rust (MSVC toolchain) and VS Build Tools with the C++ workload.

```powershell
winget install Rustlang.Rustup     # or https://rustup.rs

# Desktop app (Tauri v2). Frontend assets are embedded by cargo; no Node build step.
cargo build --release -p organizer-desktop
#   -> target\release\organizer-desktop.exe

# CLI
cargo build --release -p organizer-cli
#   -> target\release\organizer.exe
```

The desktop app needs the Microsoft Edge WebView2 runtime. Windows 11 includes it;
on Windows 10 install the Evergreen runtime from
<https://go.microsoft.com/fwlink/p/?LinkId=2124703>. The app shows a clear dialog
if the runtime is missing.

`ui/` is plain HTML, CSS and JavaScript served from the embedded assets. The build
works offline and there is no framework or bundler.

## Desktop UI

The app is a single portable exe with a frameless window, a light sidebar, seven
screens, a tray icon and a single-instance guard. Closing the window while watch
mode is active hides it to the tray; use the tray menu (Open / Stop Watching /
Quit) to return or exit.

- **Dashboard** - real journal analytics only: files moved, bytes, runs, recycled
  items, deltas against the previous equal window, category arcs, daily spline,
  watch/recycling tiles and top-category rings. A period with no runs shows an
  honest empty state. "Data moved" only counts moves whose journal recorded a size;
  older runs are flagged as predating byte logging. Timeframe 7/30/90 days.
- **Organize** - pick a folder, choose the conflict policy (rename / skip /
  overwrite_if_newer), scan with progress, review the plan table (checkbox, action,
  source, destination, rule), untick anything you do not want, preview the
  conflict-resolved result, then Execute behind a confirmation. The summary toast
  and result panel point at History for undo.
- **Cleanup** - analyze a folder, review duplicates, junk, empty folders, old
  installers and large cold files with confidence chips (high/medium/low) and
  reasons, select all / none / high, then Recycle selected. The confirmation says
  "Recycle Bin only, never permanent". Notes from the analyzer are shown as a
  banner; recycled items stay listed in History for manual restore.
- **File types** - the built-in catalog (31 categories, 274 extensions) with a
  category card grid and a searchable extension table. Badges show which layer
  decides each destination: **Catalog**, **User rule**, **Override**, or
  **Disabled** (left alone). Overrides live under `[filetypes]` in `organizer.toml`.
- **Rules** - ordered rule cards with up/down controls; name, comma-separated
  extensions, destination, and a collapsible condition grid (glob, regex, size,
  modified/created date bounds, source under). Saving compiles the rules first, so
  a bad regex, glob or protected destination is reported on the rule and never
  written. The safety settings card edits include hidden/system, protect system,
  conflict policy and **Excluded subfolders** (Add folders checklist / Remove).
- **History** - newest-first table of runs with status, moves, bytes, recycled
  count and root. Undo opens a dry-run preview with the moves that will be
  reversed, a manual Recycle Bin restore list, and a warning if watch mode is
  active. Confirming refreshes the table and disables a second undo for that run.
  A journal with unreadable lines is marked "Journal damaged" and its Undo is
  disabled rather than attempting a partial restore.
- **Watch** - enable watch mode, set a 1-60 s quiet period, add/remove folders and
  Apply. Shows the active watcher count, the applied settings, and a live feed of
  Started / Organized / Checked / Stopped / error events with timestamps, newest
  first (capped at 200 in the session). Stop Watching turns the watchers off.

Every destructive confirmation focuses Cancel first. Filesystem strings are
rendered as text, never markup. Toasts report success, warnings and errors.

## Catalog and `[filetypes]` overrides

The built-in catalog covers common extensions so upgrades add categories without
touching your config. Resolution order is always:

1. Your `[[rules]]` (first match wins, user rules always beat the catalog),
2. `[filetypes]` per-extension overrides,
3. the built-in catalog.

```toml
[filetypes]
srt = "Subtitles"    # override the catalog destination
tmp = ""             # empty value: leave .tmp files alone
```

User rules and overrides are never silently replaced by an upgrade. The File types
screen shows the effective destination and the deciding layer for every extension.

## Excluded subfolders (keep projects intact)

Organize, Cleanup and Watch scan the selected folder recursively. If a project
folder lives inside that tree, its files would be separated into the root's
category folders. Keep it intact by adding the project folder to the shared
**Excluded subfolders** list:

1. Rules → Safety and settings → Excluded subfolders → Add folders.
2. Pick a parent folder once, then tick any of its immediate subfolders (or the
   parent itself). A ticked folder excludes everything inside it.
3. Save settings.

The checklist has a name filter, Select all / Clear, and a hidden/system toggle;
Project badges mark folders containing `.git`, `Cargo.toml` or `package.json`.
Already-excluded rows are ticked and disabled. Clear all removes the whole draft
list after a confirmation. Paths that no longer exist show a Missing badge and a
missing count in the operation summaries, because they protect nothing.

The same list applies to all three operations and is re-checked at Execute. Each
of Organize, Cleanup and Watch shows a summary line with the count and a Manage
link that opens this editor. Watchers re-read the exclusion list before every
pass, so saving a new exclusion needs no Apply; Apply is still used to change
watched folders or debounce.

The list is stored as `extra_protected` in `organizer.toml`. Adding a folder that
is the selected scan root itself makes that scan refuse the root with the usual
protected-path error. `exclude_globs` is separate: it matches file or folder
**names** at any depth (for example `node_modules`), not full paths.

## Quick start (CLI)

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

Cleanup suggestions (suggest-only):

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

## Watch mode (opt-in)

```powershell
organizer watch C:\Users\me\Downloads --debounce-secs 5    # Ctrl+C to stop
```

- Filesystem events are debounced: a burst of writes produces one organize run.
- Watch runs only ever MOVE files, apply the same safety policy, and journal every
  non-empty run, so `organizer undo <RUN_ID>` works as usual.
- Writes inside the journal/data folder never retrigger a run.
- Watch settings persist to `data/watch.toml`. The desktop Watch screen shows the
  saved folders and the applied state; saved watch mode resumes when the app starts.
  Exclusions are re-read before every pass; Apply reloads changed
  folders/debounce. Closing the window while watching hides to the tray and keeps
  organizing.
- The desktop app shows a live event feed and the active folder count.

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
The desktop app uses the same portable-first data directory for config, journals
and watch settings; dashboard analytics are computed from the journals and cached
in memory. A config that exists but cannot be read or parsed is reported as an
error and blocks saves; it is never silently replaced by defaults. Config writes
are atomic (temp file + rename).

## Config (TOML)

```toml
[settings]
conflict = "rename"            # skip | rename | overwrite_if_newer
protect_system = true
include_hidden = false
include_system = false
extra_protected = ["C:\\Users\\me\\Important"]   # excluded subfolders (whole subtrees)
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

Automated suite: `cargo test --workspace` covers the rules engine, conflict
handling, safety classification, junctions, long paths, journals, undo,
duplicates/hardlinks/locked files, junk, empty folders, stale heuristics,
recycle-only deletes, watch debounce/coalescing/never-delete, and schtasks
argument building. The desktop app is exercised over the WebView2 DevTools
protocol in `scripts/cdp-*.mjs` (screens, IPC, tray, single instance, charts,
10k-file plans, confirmations).

## Known limitations (deliberate)

- Recycle Bin restore has no reliable Windows API: undo reverses moves
  automatically and lists recycled files for manual restore from the bin.
- Hardlink twins are collapsed via GetFileInformationByHandle (not reported
  as duplicates). Registry-based installer detection: later enhancement.
- Large-cold suggestions are low confidence: NTFS last-access updates are
  commonly disabled system-wide.
- Watch mode reacts to filesystem events only; it does not catch writes made
  while the app is closed (use `schedule` for that).
- Undoing a watch run while that folder is still watched may be re-organized
  by the next event; the undo dialog warns about this.
- Treemap, context-menu verb, rules import/export, installer: later.
- `source_under` matching is case-sensitive on path components.
- Windows filenames cannot contain `<`, `>`, `"`, `|`, `?` or `*`; the UI still
  renders any such names literally if a journal from another filesystem contains
  them.

## Layout

```
crates/organizer-core      engine: config, rules, scan, safety, plan, execute,
                           journal, undo, cleanup, watch, analytics, catalog
crates/organizer-cli       clap CLI (dry-run default), watch + schedule verbs
crates/organizer-desktop   Tauri v2 shell, command layer, tray, single instance
ui/                        vanilla HTML/CSS/JS: screens, charts, styles, fonts
docs/design/               confirmed desktop UI brief
docs/plans/                implementation plans
DESIGN.md                  confirmed engine design + decision log
```
