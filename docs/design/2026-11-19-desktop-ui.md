# Desktop UI v2 + File-Type Catalog (design confirmed 2026-11-19)

Status: CONFIRMED (understanding lock, approaches, design parts 1-3 all approved).

## Understanding summary

- Replace the egui desktop app with a Tauri v2 app: Rust core unchanged in behaviour, static
  HTML/CSS/JS frontend, single portable exe, WebView2 runtime.
- Visual target: soft minimalist SaaS dashboard - frameless Win11 window, light sidebar, pastel
  KPI cards, hero composite card (radial arcs + equalizer bars + Bezier spline), split bottom row.
- Add a built-in file-type catalog (~300 extensions / ~25 categories: apk, torrent, srt, disk
  images, 3D/CAD, ROMs, ebooks, fonts, code...), browsable and searchable in the app.
- User rules always win; catalog rules cover every extension no user rule claims, so upgrades add
  categories without touching config. `[filetypes]` overrides in `organizer.toml` replace or
  disable single extensions.
- Dashboard numbers come from real run journals. Nothing is sampled or invented; periods with no
  data render an honest empty state.
- Engine, safety model, Recycle-Bin-only deletes, journals, undo and watch semantics are
  unchanged.

## Non-goals

- No cloud, accounts, telemetry or network calls. No engine behaviour change beyond catalog rules
  and the additive journal `size` field. No scheduler/tray redesign beyond what is specified
  here. No installer work.

## Assumptions

- Windows 11 with WebView2 present. If WebView2 is missing the app shows an install message
  instead of failing silently.
- Vanilla ES modules, no bundler, no npm. Tauri global API (`withGlobalTauri: true`) wrapped in
  one `ui/app/ipc.js` module.
- Plus Jakarta Sans (OFL) bundled as woff2 with a system-ui fallback; charts are hand-written SVG,
  no chart library.
- Default window 1240x840, minimum 980x640.
- Sidebar nav: Dashboard, Organize, Cleanup, File types, Rules, History, Watch.
- Machine name from the OS; profile tile shows the Windows username and "Local only".
- The egui crate is deleted once parity is reached; `organizer-core` stays UI-agnostic.
- `cargo build --release` must embed `frontendDist` without the Tauri CLI. This is verified in
  Task 1; if it fails, `tauri-cli` is installed and `tauri build` is used instead.

## Decision log (additions)

| Decision | Alternatives | Why |
|---|---|---|
| Tauri v2 + vanilla HTML/CSS/JS | egui custom paint, local web UI | Real CSS gives exact radii, shadows, gradients and blurred glows; single exe; no Node build step |
| `withGlobalTauri: true` + `ipc.js` wrapper | bundled `@tauri-apps/api` | No bundler; one module keeps the rest of the UI free of Tauri globals |
| Folder picker through Rust `rfd` only | `tauri-plugin-dialog` | No dialog capability exposed to the webview; JS capabilities stay window-only |
| `transparent: false`, `shadow: true` | transparent frameless | Transparent WebView2 on Win11 causes resize flicker, breaks Aero Snap, hurts compositing; DWM gives real rounded corners and shadow |
| Radius 0 while maximized | keep CSS radius | Avoids corner gaps against the maximized frame |
| `tauri-plugin-single-instance` | allow multiple processes | Second launch must focus the existing window, not fight over watchers and journals |
| Tray menu Open / Stop Watching / Quit | reuse close button | Close hides while watching; Quit stays an explicit, unambiguous exit |
| Shared operation lock in core | ad-hoc suppression | Manual execute/undo and watcher runs cannot interleave on the same root |
| Analytics cache keyed `(path, mtime, len)` | directory mtime, path only | NTFS append does not always bump parent mtime; rapid writes can share a timestamp |
| `ipc::Channel` progress for scan/execute | silent invoke | 10k-file folders need progress feedback without changing the command architecture |
| `textContent` + `createElementNS` only | template strings / innerHTML | Filenames may contain `<`, quotes or unusual Unicode; no framework auto-escaping exists |
| Catalog embedded + user overrides | editable file only, GUI editor | Defaults always exist, upgrades add categories, config stays small |
| User rules > catalog rules > no action | catalog first | Predictability; user edits are never silently overridden |
| Journal `size: Option<u64>` | recompute from disk, SQLite | Disk state changes and undo move files; additive field keeps old runs readable |
| Teal `#0D9488` + amber `#F59E0B` | cobalt `#2563EB`, purple (banned) | Matches existing identity and the approved palette |

## Architecture

```
organizer-core      (lib)  unchanged safety/engine + catalog + analytics + journal size
organizer-cli       (bin)  unchanged; catalog rules apply automatically
organizer-desktop   (bin)  Tauri v2 shell, commands, tray, single instance
ui/                        static frontend embedded as frontendDist
  index.html
  styles/tokens.css, shell.css, screens.css, components.css
  app/ipc.js, app/shell.js, app/dashboard.js, app/organize.js, app/cleanup.js,
      app/filetypes.js, app/rules.js, app/history.js, app/watch.js, app/charts.js
  assets/fonts/plus-jakarta-sans-*.woff2, assets/brand.svg
```

Tauri commands (serde DTOs, blocking work on `spawn_blocking`, no path bypasses core):

`catalog`, `analytics(days)`, `scan_plan(root, channel)`, `preview(plan)`,
`execute(plan, channel)`, `suggest(root, channel)`, `history`,
`undo_preview(run_id)`, `undo_apply(run_id, channel)`, `config_load`, `config_save`,
`rules_save(rules)`, `watch_status`, `watch_apply(settings)`, `watch_stop`, `pick_folder`.

Events: `watch://event` (started / organized / error / stopped), `op://done` (invalidate
analytics), `op://progress` fallback for older WebView2 channel support.

Window: `decorations: false`, `transparent: false`, `shadow: true`. Top bar carries
`data-tauri-drag-region` only on the empty strip; caption buttons and inputs are excluded.
On resize, JS calls `isMaximized()` and sets radius 0 when maximized.

Capabilities (`capabilities/default.json`): `core:event:allow-listen`,
`core:event:allow-unlisten`, `core:window:allow-start-dragging`,
`core:window:allow-minimize`, `core:window:allow-toggle-maximize`,
`core:window:allow-close`. No fs/shell/dialog capabilities.

Tray: Open (show + focus), Stop Watching (stop watchers, keep window), Quit (stop watchers,
exit process). Close request while watching: `api.prevent_close()` + `window.hide()`.

Single instance: second launch shows and focuses the existing window.

## Catalog

`crates/organizer-core/src/catalog.toml`, embedded with `include_str!`, parsed once with serde:

```toml
[[category]]
id = "apps"
label = "Apps"
destination = "Apps"
extensions = ["exe", "msi", "msix", "appx", "apk", "aab", "ipa", "dmg", "pkg", "deb", "rpm", "appimage"]
```

Validation tests: unique extension across categories, lowercase, no leading dot, non-empty
destination, destination not under a protected root. Category ids are stable; labels are display
only.

Effective order inside `rules::compile`: user rules in file order, then one extension-only catalog
rule per category, then unmatched files produce no action. Overrides:

```toml
[filetypes]
srt = "Documents/Subtitles"   # replace the catalog destination
torrent = ""                  # leave in place
```

An override replaces the catalog entry for that extension (it is removed from its category).
The File types screen shows the effective mapping and marks extensions handled by a user rule.

## Journal and analytics

- `OpRecord` gains `size: Option<u64>` (serde default), written for moves and recycles.
- Per run: effective moves = `move(done)` minus `undo_move(done)`; undone work does not inflate
  KPIs and is surfaced as "reversed" instead.
- `analytics(days)` aggregates: moves, bytes (only where `size` exists, with `bytes_complete`
  flag), runs, errors, recycles, undos, per-day `{date, moves, bytes, runs}`, per-category
  counts/bytes from the destination's first component under the run root, watch-run counts.
- Deltas compare with the previous equal window; `--` when there is no prior data.
- Cache: in-memory map keyed `(journal path, mtime, len)`, cleared when `execute`, `undo_apply`
  or a watch run completes.
- Dashboard KPI 3 is "Recycled items" (bytes recycled), because suggestion counts are not
  journaled. "Suggestions found" stays a live number on the Cleanup screen. No invented totals.
- Legacy runs without `size` still count for files; the UI states "sizes recorded since v0.4".

## UI mapping

Tokens: `--bg-canvas #FFFFFF`, `--bg-sidebar #F8F9FB`, `--text-primary #111827`,
`--text-muted #6B7280`, `--accent-primary #0D9488`, `--accent-secondary #F59E0B`,
pastels `#ECFDF5 / #FFF1F2 / #EFF6FF / #FFF7ED`, radii 20/16/12, card shadow
`0 12px 32px -4px rgba(15,23,42,.05), 0 0 0 1px rgba(15,23,42,.04)`, control shadow
`0 6px 20px -4px rgba(15,23,42,.06)`. All stat text `font-variant-numeric: tabular-nums`.

- Shell: 232px sidebar; brand; nav with 20px inline SVG outline icons; active = teal icon/text +
  3px left indicator; status widget (machine, watch state, last run); profile tile at bottom.
  Top bar: search (current screen), screen-specific filter, bell with error/undo dot, avatar menu
  (data folder, config, quit), caption buttons outside the drag strip.
- Dashboard: 4 pastel KPIs (Files organized / Data moved / Runs / Recycled items) with deltas;
  hero card = concentric category arcs, hero counter + two equalizer sparklines, daily-move
  spline with glowing endpoint and footer (runs, errors, undos); bottom left two stepped
  sparkline tiles (watch runs, recycled items); bottom right four category rings with arrows and
  radial glows. Empty period = dashed hero, zeroed KPIs, "Plan a folder" action.
- Organize: folder card with picker, conflict dropdown, scan; plan table with checkboxes and
  rule chips; preview drawer; sticky footer with counts, Preview and Execute (confirm dialog).
- Cleanup: live KPI strip (found bytes, duplicates, junk, empty folders), table with confidence
  chips, select-high, Recycle confirm; notes from the report shown as a banner.
- File types: search, category card grid, extension table (extension, category, destination,
  rule badge), override explanation.
- Rules: ordered cards, up/down, inline fields, validating save.
- History: table with status chips, undo preview and confirm.
- Watch: enable, debounce, folder list, live feed, "never deletes" note.

## Frontend safety rules

- No `innerHTML`. All filesystem strings go through `textContent` / `setAttribute`; SVG through
  `document.createElementNS`.
- No emojis. Icons are inline SVG, 1.5px stroke, 20px grid.
- No purple/violet/indigo/magenta/fuchsia values; colour only through the tokens above.
- `prefers-reduced-motion: reduce` disables chart draw-in and pulse animations.
- Confirmation dialogs for execute, recycle and undo. Destructive buttons are never the default
  focus.

## Failure modes

Corrupt journal lines are skipped and surfaced in the bell. Legacy sizes are absent but counted
correctly for files. Progress events are throttled (~100ms). Manual operations and watcher runs
share one lock; watcher events received during a manual run on that root are dropped. Protected
roots, locked files and reparse points keep current behaviour and surface as toasts, never as
crashes. Missing WebView2 shows an install message.

## Verification

- Rust tests: catalog validation, precedence (user > catalog > none), override replace/disable,
  journal size round-trip plus legacy parse, analytics aggregation with journal fixtures
  (undo subtraction, legacy sizes, empty period, category buckets).
- UI verification: dev build with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`,
  driven with Playwright over CDP: load each screen, assert zero console errors, screenshot each
  for visual review at 1240x840 and 980x640.
- Manual checks on this machine: frameless drag, maximize radius, tray hide/restore, second
  launch focuses the existing window, close-while-watching hides, Quit exits.
- `cargo test --workspace` green; release build of all three binaries; exe launched from a clean
  folder to confirm portable data dir behaviour.

## Risks

- Tauri without the CLI: asset embedding is usually handled by `tauri-build` plus
  `generate_context!`; verified first. Fallback: install `tauri-cli` and use `tauri build`.
- Tauri download size is large; builds may be slow on this machine (crates.io has been flaky).
- Visual fidelity depends on WebView2's font rendering; screenshots reviewed before sign-off.
- Deleting the egui crate mid-way would leave no UI if Tauri stalls; it is removed only after the
  new app reaches parity (organize, cleanup, rules, history, watch).

## Implementation outline

1. Core: catalog + precedence + overrides + journal size + analytics + tests.
2. Shell: Tauri crate, window chrome, IPC wrapper, single instance, tray, capabilities.
3. Screens: dashboard (charts), organize, cleanup, file types, rules, history, watch.
4. Verification: Playwright pass, manual Windows checks, release build, docs, delete egui crate.

## Review hardening (2026-11-20)

- Config: a missing file still means defaults, but a read/parse failure is an
  error surfaced to the caller. `config_save`/`rules_save` refuse to overwrite an
  unreadable file, and both config and watch settings are written atomically
  (same-directory temp file + rename).
- Plans: preview/execute recompile the current rules and reject a client plan
  whose move sources or delete targets fall outside its root, or whose
  destination is not what the matching rule renders. This preserves configured
  absolute destinations while closing the round-trip trust gap.
- Undo: an undo with any failed reverse leaves the run retryable instead of
  appending `undo_end`. Journals with unreadable lines are marked damaged in
  History, undo is disabled/refused, and the bell lists the run.
- Watch: watcher registration happens before the handle is returned, so failed
  watchers are not counted active. Saved watch mode resumes on launch. If no
  watcher starts, the mode is persisted off. Watch excludes the portable config
  file as well as the data dir. Tray stop/quit join watchers off the event loop.
- UI lifecycle: the router runs a per-screen teardown (listeners, analytics
  observer, `.modal` dialogs) and focuses the new screen heading. Selection
  changes invalidate the Organize preview, including an in-flight request.
  Dashboard timeframe responses are sequence-guarded; the search field hides on
  screens without a handler.
- Correctness: recycled overwrite sizes are captured before the Recycle Bin
  takes the file; cleanup prunes excluded subtrees; catalog overrides normalize
  their keys; the analytics cache includes the current UTC date; run ids are
  strictly `YYYYMMDD-HHMMSS[-N]`.
- Accessibility: progress bars expose `role="progressbar"` with values, and the
  remaining table headers carry `scope="col"`.
