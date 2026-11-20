# Subfolder exclusions - design (confirmed 2026-11-20)

## Understanding summary

- Organize, Cleanup and Watch scan the selected folder recursively. A project
  folder inside that tree has its files separated into the root's category
  folders, which breaks the project.
- Add one shared **Excluded subfolders** list so folders can be kept out of every
  operation.
- Manage the list in Rules -> Safety and settings with an **Add folders** checklist
  (pick a parent once, tick multiple immediate subfolders) plus Remove.
- Organize, Cleanup and Watch show a read-only summary with the count and a
  Manage link that opens the editor.
- Store the list in the existing `settings.extra_protected` field. Scans and
  cleanup prune those paths, execute refuses them, and watch passes now re-read
  the list before every pass. The editor adds the multi-select checklist.
- Out of scope: per-operation exclusions, top-level-only mode, a name-glob
  editor, a dedicated nav screen.

## Decision log

| Decision | Alternatives | Why |
|---|---|---|
| One shared exclusion list | per-operation choices; both | A project should stay protected everywhere, not only in the operation where it was remembered. Chosen by the user. |
| Editor in Rules -> Safety and settings | editor on every screen; dedicated screen | One source of truth and one Save button; the three operation screens show a summary and Manage link. Chosen by the user. |
| Reuse `settings.extra_protected` | new `exclude_subfolders` field | The engine already enforces it in scan, cleanup, watch and execute; no config migration or duplicate policy. |
| Add folders checklist with the native picker | one-at-a-time Add folder; raw textarea | Less error-prone for paths, and one picker visit can exclude many sibling projects. Chosen by the user. |
| Summary always visible | only when the list is non-empty | Makes the feature discoverable and shows "No subfolders excluded" when relevant. |
| Watch Apply stays enabled while watching | stop/start; separate Restart button | Apply is still the way to reload watched folders/debounce, but exclusions are now re-read at the start of every pass, so a settings save needs no Apply. |
| Paths are absolute; a parent covers its subtree | relative paths; per-file exclusions | Matches the safety policy's prefix rule and keeps the model simple. |

## Behavior

- The list is shared by Organize, Cleanup and Watch and re-checked by Execute.
  Descendants of an excluded folder are covered.
- Excluding the selected scan root makes that scan refuse the root with the
  existing protected-path error; the UI shows the error toast.
- Excluded folders are pruned before hashing/analysis: duplicates, temp files and
  empty folders inside them are not suggested by Cleanup.
- Watch events whose paths are all inside an excluded folder, the data dir or
  the config file are ignored before debounce, so noisy projects do not trigger
  constant passes. If an exclusion changes, the config stamp refreshes the event
  filter.
- Watch passes re-read `extra_protected` from the config before scanning, so
  saving a new exclusion protects the folder on the next pass without Apply.
- `exclude_globs` remains a separate TOML-only list that matches file or folder
  **names** at any depth, not full paths.
- The editor only adds existing folders through the picker. **Add folders** picks a
  parent once, then offers the parent itself plus its immediate subfolders in a
  filterable checklist; the existing Remove buttons stay the only removal path.
  Paths already in the TOML are shown as listed rows and as ticked, disabled
  checklist rows.

## Non-functional

- No new persisted fields. The only engine changes are re-reading
  `extra_protected` at the start of each watch pass, filtering watcher events by
  excluded prefix, and platform-aware path comparison. The list is small and
  pruning is cheaper than scanning excluded projects.
- Exclusions only prune or refuse paths. A watcher pass re-reads the list before
  scanning, so a newly saved exclusion cannot be bypassed by stale settings.
- The settings save reuses the existing `config_save` path and validation.
- The UI adds picker/health commands; there is no new persisted state or
  migration.

## Verification

- Seed `projects/alpha` in a parent tree. Organize showed only the inbox moves and
  a protected-path skip for the project; no project file was planned.
- Cleanup on the same parent reported 0 suggestions and no paths under the
  project, despite duplicates, a temp file and an empty folder inside it.
- Watch on the parent moved the inbox files and left `projects/alpha` intact; the
  feed showed the pass.
- Removing the exclusion and saving made the project files reappear in the next
  Organize plan.
- The summary showed the count and note on all three screens; Manage opened Rules
  and focused the Add folders button. The first picker/checklist flow was later
  verified against the full Add folders design (see the review revisions below).
- `cargo test --workspace` and a release build remain green.

## Add folders checklist (confirmed 2026-11-20)

### Understanding summary

- Adding exclusions one native-picker visit at a time is slow when a parent holds
  many project folders.
- Replace the single **Add folder** button with one **Add folders** flow: pick a
  parent once, then tick multiple folders in a checklist.
- The checklist lists the parent itself plus its immediate child directories.
  Ticking a folder excludes its whole subtree, so no nested tree is needed.
- Already-excluded folders appear ticked and disabled. The flow is add-only;
  removal stays with the existing Remove buttons.
- Filtering and Select all / Clear keep a 50-200 folder list manageable.
- Adding updates the draft list and marks settings dirty. The existing **Save
  settings** remains the only write.

### Assumptions

- Immediate children only. Hidden and system directories are listed but hidden
  behind a toggle that is off by default.
- The backend opens the picker and returns the child list in one command, so the
  webview never asks to enumerate an arbitrary path. The webview only passes the
  last Organize/Cleanup roots plus Watch folders so the server can warn when the
  parent covers a live scan root.
- The modal closes after Add and toasts the count; duplicate paths are skipped.
- No config format change: the list is still `settings.extra_protected`.
- The parent itself is selectable so the old single-folder use case still works.

### Final design

**Backend**

- New DTO `ExclusionParentDto { parent, folders: [{ name, path, hidden, system,
  project }], coversActiveRoots }`; `path` is canonical and absolute, `name` is
  the display name, and `project` marks `.git`/`Cargo.toml`/`package.json`.
- New command `pick_exclusion_parent(window, activeRoots)` opens the native
  folder picker, then lists the chosen folder's immediate child directories. It
  accepts no path from the webview.
- `list_immediate_subfolders(parent)` is a separate testable helper. It returns
  directories only, no recursion, sorted by name (case-insensitive), includes
  hidden/system entries, skips unreadable children, and errors on an unreadable
  parent. Reparse points are listed but never descended.
- Register the command and `exclusion_health` in the Tauri invoke handler. No new
  capability or filesystem permission is added.
- `exclusion_health` checks each saved path and returns the missing ones; missing
  paths stay in the TOML but cannot protect anything.

**UI**

- New `ui/app/exclusion-model.js` holds the pure filter/selection/merge logic;
  `ui/app/exclusion-picker.js` exports
  `pickExcludedFolders({ parent, folders, excluded, coversActiveRoots })`.
- The modal uses the native `<dialog>` element with a labelled header showing the
  parent path, a disabled parent row when it covers a live scan root, a name
  filter, a hidden/system toggle (off by default), Select all / Clear, a
  scrollable checklist, and a footer with the selected count, Cancel and
  "Add N folders" (disabled at zero).
- Rows may show Project, Hidden, System and Excluded badges. Project is a badge
  only; nothing is pre-ticked.
- Select all only ticks visible, not-already-excluded child rows and never the
  parent. Filtering never changes ticks.
- Add merges the returned paths into `extraProtected` with the existing
  case-insensitive, trailing-separator-insensitive duplicate check, marks settings
  dirty, re-renders the exclusion list, refocuses **Add folders**, and toasts the
  number added.
- Cancel, Escape or a zero selection closes without changes. Clicking outside the
  panel does not close it, so ticks cannot be lost accidentally.
- The list is capped around 320px high; names use one-line ellipsis with the full
  path in the title and accessible label. Strings stay `textContent`.

### Edge cases

- No child folders: parent row plus an empty-state message.
- Parent already excluded: row ticked and disabled; children remain selectable
  (redundant now, but survive removing the parent later).
- Parent equals or contains an active Organize/Cleanup/Watch root: the modal
  shows a warning listing those roots and disables the parent row, because
  excluding it would make that scan refuse its root.
- Missing saved paths: the Rules list shows a Missing badge, the operation
  summaries show a missing count, and the editor hint says those paths protect
  nothing.
- Long/Unicode names: ellipsis plus full tooltip; no markup.
- Folder disappears between listing and Add: the path is still stored; harmless.
- Picker cancelled: no modal, no change.
- Listing fails: error toast, draft untouched.
- Save fails: the existing settings error banner and draft remain.

### Decision log

| Decision | Alternatives | Why |
|---|---|---|
| One Add folders button replaces Add folder | two buttons; checklist only | One flow covers both a folder and its children without crowding the editor. Chosen by the user. |
| Parent + immediate children, no nested tree | full expandable tree; single picker | A ticked folder already covers its subtree, and 50-200 siblings stay easy to scan. Chosen by the user. |
| Add-only checklist | manage/remove through the checklist | Keeps the flow single-purpose; the existing Remove list remains the removal authority. Chosen by the user. |
| Server-side picker + listing in one command | separate list command taking a path | The webview cannot enumerate arbitrary locations. |
| Modal, not an inline panel | expanding section in Rules | 200 rows would push Save far away and dominate the page. |
| Name filter + Select all / Clear | plain scroll list | Explicit requirement for the expected 50-200 folder range. |
| Hidden/system toggle off by default | always show; always hide | Dev folders are usually visible, while `.git` and build output stay out of the way until requested. |
| Parent row disabled when it covers a live scan root | warning only | Prevents a footgun where the next scan of that root is refused. |
| Clear all button with confirmation | multi-select removal | One obvious reset without a second selection model. |

### Verification

- Rust unit test for the listing helper: folders only, sorted, hidden/system
  included, no recursion, files ignored, missing parent errors.
- Real app: pick a parent with several children, tick a mix, Add, confirm only new
  paths entered the draft, reopen to see them ticked and disabled, Save, then
  confirm Organize/Cleanup skip those folders.
- 980x640 screenshot with a long filtered list.
- `cargo test --workspace` and release build green.

## Review revisions (2026-11-20)

### Findings and decisions

| # | Finding | Verified in code | Change |
|---|---|---|---|
| 1 | Running watchers keep `extra_protected` from spawn until Apply. | `watch::spawn_inner` cloned `cfg` once; `organize_once` used it for every pass. | Each debounce pass now reloads `extra_protected` under the operation lock before scanning. A missing config means no exclusions; an unreadable config skips the pass with an error. Watcher events now also filter data/config/excluded prefixes, refreshed by config mtime. |
| 2 | Select all must not tick the parent row. | Parent row is a separate control in the new picker. | `selectAllVisible` only touches visible child rows; tests cover it. |
| 2 | Parent can cover an active scan root. | Organize/Cleanup roots are screen state; Watch roots are in `watch_status`. | The picker command receives those roots, returns the covered ones, and the modal shows a warning and disables the parent row. |
| 3 | Windows verbatim paths, UNC, junctions and case could break prefix matching. | `canonical_lossy` already strips `\\?\` via dunce, and scan/cleanup/execute canonicalize before comparing. Plain `Path::starts_with` was still case-sensitive and used in a few places. | Added `safety::path_starts_with` / `path_eq` (Windows case-folded, separator-safe) and used them for protected roots, scan/cleanup excludes, execute root checks and watcher filters. Tests cover verbatim, UNC, junctions and case. |
| 4 | Absolute exclusions silently stop protecting after rename/move. | Exclusions are stored paths; the engine has no health signal. | `exclusion_health` reports missing saved paths. The Rules list shows a Missing badge, and every operation summary shows a missing count in warning style. |
| 5 | Shared `extra_protected` semantics. | SafetyPolicy builds protected roots from it; scan, cleanup, execute and watch all use that policy or the same list. It is path-based and can contain files as well as folders. | The field remains the single source of truth. Pre-existing entries (including files) appear in the editor with Remove buttons; this is intentional because removing one unprotects it. Health treats an existing file as present, not missing. The label stays "Excluded subfolders" but the hint explains it is path-based. |
| 6 | Watch event noise from excluded folders. | `relevant` only ignored the data dir. | Events whose paths are all under data/config/exclusions are ignored before debounce; tests cover mixed batches and case. |
| 6 | Clear all / multi-select remove. | Only per-row Remove existed. | Added Clear all with a confirmation dialog. |
| 6 | Add at zero selection. | New modal disables Add at zero. | Add button is disabled and labelled "Add folders" until something is ticked. |
| 6 | Hidden/system toggle. | The listing already returns flags. | Toggle is off by default; Select all only touches visible rows. |
| 6 | Project badge. | Not present. | `.git`, `Cargo.toml` or `package.json` in a child sets a Project badge; nothing is pre-ticked. |
| 7 | Docs had a typo and an outdated verification line. | Behavior said "shown as removed/list rows"; verification described the old Add button. | Corrected and replaced with the Add folders flow. |
| 7 | No JS tests. | No JS test harness existed. | Added root `package.json` (type module, no dependencies), pure `exclusion-model.js`, and `scripts/exclusion-picker.test.mjs` with 9 tests for select-all, filtering, disabled rows and dedupe. |
| 7 | "Exclusions cannot cause a move or delete" was too strong. | Watchers could previously act on stale settings. | Replaced with the per-pass reload statement; the stale-watcher caveat is removed because the fix is implemented. |

### Shared-field semantics

`settings.extra_protected` is the same list everywhere:

- `SafetyPolicy::from_settings` canonicalizes it into `protected`, which scan,
  cleanup and execute consult.
- Scan and cleanup additionally receive the data dir/config path as path
  excludes; watch passes receive the same policy plus their reloaded exclusions.
- Execute rechecks each source/delete path against the protected policy and the
  plan root.

Because the field accepts paths, not only folders, a pre-existing file entry is
shown with Remove and is not labelled Missing while the file exists. This is
acceptable and documented: the editor is now the safe way to remove any protected
path, including entries added for other reasons.

### Updated verification

- `safety` tests: verbatim `\\?\` path equals the plain path after
  `canonical_lossy`; UNC share/folder boundaries; nonexistent-tail case folding;
  junction routes resolve to the excluded target.
- Watch tests: a pass with a spawn-time config that has no exclusions reads the
  saved exclusion list and leaves the project intact; event filtering ignores
  data/excluded paths and mixed batches still trigger.
- Desktop tests: listing is sorted, files/nested folders are ignored, hidden flag
  is reported, and active-root coverage only matches equal/child roots.
- JS tests: `node --test scripts/*.test.mjs` covers Select all (visible,
  not-already-excluded, never parent), filter not changing ticks, disabled rows,
  parent coverage, and dedupe merge.
- Existing Organize/Cleanup/Watch behavior and `cargo test --workspace` remain
  green; the release build and 980x640 checklist screenshots are the final gate.
- Live watch staleness check: watcher started with no exclusions, then a config
  save added `project`; writing `project/protected.jpg` and `inbox/new.jpg`
  produced one watch run that moved only the inbox file and left the project
  intact.
- Missing path check: saving a nonexistent exclusion showed the Missing badge,
  the warning hint, and `1 subfolder excluded · 1 missing` on Organize.
- Modal check with synthetic rows: parent row unticked by Select all, hidden and
  system rows absent until toggled, already-excluded row disabled, Project badge
  shown, Add disabled at zero, and the coverage warning disabled the parent row.
The desktop app is Windows-only, so the checklist and merge use lowercased,
trailing-separator-trimmed path keys. This is intentional case folding for NTFS,
not a cross-platform claim; the core helper mirrors it with `path_starts_with`.
