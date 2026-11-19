# Phase 2 Cleanup Suggestions Implementation Plan

> STATUS 2026-11-19: PHASE 2 COMPLETE. Tasks 1-3 done. cargo test --workspace: 69/69 green.
> Smoke pass: suggest/export/dry-run/apply/undo-listing; real Recycle Bin verified with one
> throwaway file. Rulings: (1) std volume_serial_number/file_index are unstable -> hardlink ids
> via windows-rs GetFileInformationByHandle on the partial-hash handle (one open per candidate);
> (2) nested empty folders: export deepest-first + dry-run simulates prior removals via a
> removed-set so preview matches apply (regression tests added).

> REQUIRED SUB-SKILL: superpowers:executing-plans + test-driven-development (inline).

**Goal:** Suggest-only cleanup (duplicates, junk, stale, old installers, empty folders) with reasons/sizes/last-access/savings; confirmed deletions via Recycle Bin, journaled, undo-listed.

**Architecture:** Reuses scan::scan snapshot (cloud/protected/reparse already filtered). cleanup module produces Suggestion list; `suggest --out` exports a Plan of new `Action::Delete` entries; existing `run --plan --apply` executes them through the same re-validation + Recycle trait + journal. Undo already lists recycle ops for manual bin restore.

**Tech Stack:** adds rayon (parallel hashing). blake3 partial (first+last 64 KiB) then full. Hardlink collapse via MetadataExt volume_serial_number+file_index.

**Spec:** DESIGN.md phase 2.

## Global Constraints
- Suggest-only: nothing deleted without an explicit Delete action in a plan + --apply.
- Never delete cloud placeholders, reparse points, protected paths, non-empty folders.
- Dry-run default; FakeBin in tests; real bin only in a single-file smoke.
- No emojis; ASCII output.

## Review Focus
1. Locked file during hashing: must be skipped with a note, never crash (test: exclusive share_mode(0) handle held open).
2. Hardlink twins: not reported as duplicates (test: fs::hard_link).
3. Same-size different-content: not duplicates (hash stage).
4. Folder filled between suggest and execute: delete refused (re-validation test).
5. NTFS last-access unreliable: LargeCold confidence Low + note (asserted in report notes).

## Tasks

### Task 1: Delete action plumbing (config cleanup settings, Action::Delete, execute branch, scan.accessed)
Tests first (tests/delete_actions.rs): cleanup defaults + old-config compat; Delete plan TOML/JSON roundtrip; delete dry-run no-change; delete apply -> FakeBin + journal recycle + undo manual_restore; protected refused; missing skipped; non-empty folder refused; empty folder recycled.
Interfaces: `CleanupSettings{duplicates_min_size=4096, large_file_min_size=104857600, cold_days=180, installer_age_days=90}` on Config; `Action::Delete{path,reason,kind:String}`; `ScannedFile.accessed: Option<SystemTime>`; execute handles Delete with full re-validation incl. folder-emptiness re-check; journal recycle detail = kind+reason.

### Task 2: cleanup engine
Files: src/cleanup/{mod,duplicates,junk,stale}.rs. Tests first (tests/cleanup.rs): duplicates found/one-kept/savings; same-size-diff-content rejected; min_size filter; hardlinks collapsed; locked file skipped+note; zero-byte; temp patterns (.tmp/.bak/.old/~$*/.crdownload/.partial/.organizer-part); nested empty folders incl. parent collapse, root never, junction-containing dir never; old installer heuristic (Downloads component + age); large cold file (FileTimes::set_accessed); protected never suggested; report notes include last-access caveat.
Interfaces: `Suggestion{path,kind,reason,size,last_access,last_modified,confidence,group:Option<String>}`, `SuggestionKind{Duplicate,ZeroByte,TempLeftover,EmptyFolder,LargeCold,OldInstaller}`, `Confidence{High,Medium,Low}`, `CleanupReport{suggestions,potential_savings,scanned_files,notes}`, `suggest(root,&SafetyPolicy,&CleanupSettings,&ScanResult,exclude_globs,exclude_paths)->Result<CleanupReport>`.
Duplicates: size groups (>= min_size, >=2) -> collapse hardlink ids -> rayon partial hash -> rayon full hash -> keep lexicographically-first path, suggest rest with group=hash hex.

### Task 3: CLI suggest + smoke
`suggest ROOT [--kind all|duplicates|zero-byte|temp|empty-folders|large-cold|old-installers] [--out FILE] [--json]`; grouped ASCII output with sizes/confidence/reasons; --out writes Delete-action Plan; print_report recycle verbs; README phase 2 section.
Verify: cargo test --workspace green; throwaway smoke: suggest finds seeded dup/junk/empty/installer, dry-run clean changes nothing, plan export roundtrip; ONE real-bin single-file check (reported to user).
