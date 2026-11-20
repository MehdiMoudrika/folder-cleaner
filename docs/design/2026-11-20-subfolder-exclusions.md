# Subfolder exclusions - design (confirmed 2026-11-20)

## Understanding summary

- Organize, Cleanup and Watch scan the selected folder recursively. A project
  folder inside that tree has its files separated into the root's category
  folders, which breaks the project.
- Add one shared **Excluded subfolders** list so folders can be kept out of every
  operation.
- Manage the list in Rules -> Safety and settings, replacing the raw
  "Extra protected paths" textarea with an Add folder / Remove list.
- Organize, Cleanup and Watch show a read-only summary with the count and a
  Manage link that opens the editor.
- Store the list in the existing `settings.extra_protected` field. The engine
  already prunes those paths in scans and cleanup, refuses them at execute, and
  watch passes use the same policy. No new core behavior.
- Out of scope: per-operation exclusions, top-level-only mode, a name-glob
  editor, a dedicated nav screen.

## Decision log

| Decision | Alternatives | Why |
|---|---|---|
| One shared exclusion list | per-operation choices; both | A project should stay protected everywhere, not only in the operation where it was remembered. Chosen by the user. |
| Editor in Rules -> Safety and settings | editor on every screen; dedicated screen | One source of truth and one Save button; the three operation screens show a summary and Manage link. Chosen by the user. |
| Reuse `settings.extra_protected` | new `exclude_subfolders` field | The engine already enforces it in scan, cleanup, watch and execute; no config migration or duplicate policy. |
| Add folder / Remove list with the native picker | raw textarea; text plus picker | Less error-prone for paths; the TOML remains editable for advanced cases. |
| Summary always visible | only when the list is non-empty | Makes the feature discoverable and shows "No subfolders excluded" when relevant. |
| Watch Apply stays enabled while watching | stop/start; separate Restart button | Watchers read the exclusion list when they spawn, so one Apply reloads the running watchers after a change. |
| Paths are absolute; a parent covers its subtree | relative paths; per-file exclusions | Matches the safety policy's prefix rule and keeps the model simple. |

## Behavior

- The list is shared by Organize, Cleanup and Watch and re-checked by Execute.
  Descendants of an excluded folder are covered.
- Excluding the selected scan root makes that scan refuse the root with the
  existing protected-path error; the UI shows the error toast.
- Excluded folders are pruned before hashing/analysis: duplicates, temp files and
  empty folders inside them are not suggested by Cleanup.
- Watch events inside an excluded folder still trigger a debounce pass, but the
  pass prunes the folder, so nothing inside moves.
- Changing the list while watchers are running requires Apply on the Watch screen;
  the summary note says so.
- `exclude_globs` remains a separate TOML-only list that matches file or folder
  **names** at any depth, not full paths.
- The editor only adds existing folders through the picker; paths already in the
  TOML are shown and can be removed.

## Non-functional

- No new persisted state or engine API; the list is small and pruning is cheaper
  than scanning excluded projects.
- Exclusions are protective: they cannot cause a move or delete.
- The settings save reuses the existing `config_save` path and validation.
- UI-only change; there is no new maintenance surface in the core.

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
  and focused the Add folder button. The Add button opened the native picker and
  cancelled cleanly. 980x640 had no horizontal overflow.
- `cargo test --workspace` and a release build remain green.
