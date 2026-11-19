# File-Type Catalog + Journal Analytics Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give the organizer a built-in extension catalog with user overrides, record sizes in journals, and compute dashboard analytics from those journals.

**Architecture:** `catalog.toml` is embedded in `organizer-core` and parsed once; `rules::compile` appends catalog rules after user rules so user rules always win. Overrides in `[filetypes]` replace or disable single extensions. `OpRecord` gains `size` and `origin`; a new `analytics` module aggregates journals into totals, daily buckets and category shares.

**Tech Stack:** Rust 2021, serde, toml, chrono, tempfile (tests).

**Spec:** `docs/design/2026-11-19-desktop-ui.md`

## Global Constraints

- No purple/violet/indigo/magenta/fuchsia anywhere; no Unicode emojis.
- User rules always win over catalog rules; catalog fills every extension no user rule claims.
- Old journals must still parse (all new fields `#[serde(default)]`).
- No new unsafe filesystem capability; catalog destinations are relative folder names only.
- Tests: `cargo test --workspace` must stay green after every task.

## Review Focus

1. A journal written before this change (no `size`, no `origin`) must not break analytics or undo.
2. Two categories claiming the same extension must fail a test, not silently pick one.
3. An override with an empty destination must leave that extension untouched, never fall through to catalog.
4. Undone moves must not count as organized files or moved bytes.
5. Runs older than the requested window, and malformed journal lines, must be skipped without failing the whole dashboard.

---

### Task 1: Catalog data and loader

**Files:**
- Create: `crates/organizer-core/src/catalog.toml`
- Create: `crates/organizer-core/src/catalog.rs`
- Modify: `crates/organizer-core/src/lib.rs` (add `pub mod catalog;`)
- Create: `crates/organizer-core/tests/catalog.rs`

**Interfaces:**
- Produces: `pub struct Category { pub id: String, pub label: String, pub destination: String, pub extensions: Vec<String> }`
- Produces: `impl Catalog { pub fn builtin() -> &'static Catalog; pub fn lookup(&self, ext: &str) -> Option<&Category>; pub fn validate(&self) -> Result<()>; pub fn extensions(&self) -> impl Iterator<Item = &str> }`
- Produces: `pub struct Catalog { pub categories: Vec<Category> }` (`Serialize`, `Deserialize`)

- [ ] **Step 1: Write the failing test**

```rust
// crates/organizer-core/tests/catalog.rs
use organizer_core::catalog::Catalog;

#[test]
fn builtin_catalog_covers_requested_types() {
    let c = Catalog::builtin();
    c.validate().unwrap();
    for ext in ["apk", "torrent", "srt", "iso", "epub", "blend", "woff2", "sqlite", "eml", "vcf"] {
        assert!(c.lookup(ext).is_some(), "missing extension {ext}");
    }
    assert!(c.categories.len() >= 20, "categories: {}", c.categories.len());
    assert!(c.extensions().count() >= 250, "extensions: {}", c.extensions().count());
}

#[test]
fn lookup_is_case_insensitive_and_rejects_dots() {
    let c = Catalog::builtin();
    assert_eq!(c.lookup("APK").map(|x| x.id.as_str()), Some("apps"));
    assert!(c.lookup(".apk").is_none());
    assert!(c.lookup("").is_none());
}

#[test]
fn validate_rejects_duplicates_and_bad_extensions() {
    let mut c = Catalog::builtin().clone();
    c.categories[1].extensions.push("apk".into());
    assert!(c.validate().is_err());
    let mut c = Catalog::builtin().clone();
    c.categories[0].extensions.push(".apk".into());
    assert!(c.validate().is_err());
    let mut c = Catalog::builtin().clone();
    c.categories[0].destination = "C:\\Windows\\Apps".into();
    assert!(c.validate().is_err());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p organizer-core --test catalog`
Expected: FAIL - unresolved import `organizer_core::catalog`.

- [ ] **Step 3: Implement `catalog.rs` and `catalog.toml`**

`catalog.rs`: `#[derive(Debug, Clone, Serialize, Deserialize)]` on both types, `const TOML: &str = include_str!("catalog.toml")`, `builtin()` parses once with `std::sync::OnceLock` (`expect("embedded catalog.toml is valid")`), `lookup` lowercases and rejects empty or dotted input, `extensions()` flattens. `validate()` returns `crate::Error::Other` for: duplicate extension across categories, extension not lowercase or containing `.`, empty destination, absolute destination, destination under a protected root (`SafetyPolicy::from_settings(&Settings::default()).is_protected`).

`catalog.toml` must contain at least these categories (ids are stable; labels display only; destinations are relative folder names): `apps` (exe, msi, msix, appx, apk, aab, ipa, dmg, pkg, deb, rpm, appimage), `torrents` (torrent), `subtitles` (srt, vtt, ass, ssa, sub, idx, sbv), `disk-images` (iso, img, vhd, vhdx, vmdk, qcow2, cue, mdf, nrg), `3d-cad` (obj, fbx, stl, blend, gltf, glb, 3ds, dae, step, stp, iges, igs, dwg, dxf, skp), `ebooks` (epub, mobi, azw, azw3, fb2, cbz, cbr, djvu), `fonts` (ttf, otf, woff, woff2, fon), `code` (rs, py, js, ts, tsx, jsx, java, c, h, cpp, hpp, cs, go, rb, php, swift, kt, lua, sh, ps1, bat, cmd, sql, html, css, scss, json, yaml, yml, toml, xml, ipynb), `archives` (zip, rar, 7z, tar, gz, bz2, xz, tgz), `images` (jpg, jpeg, png, gif, bmp, webp, heic, heif, tif, tiff, svg, raw, cr2, nef, arw, dng, ico, avif), `videos` (mp4, mkv, avi, mov, wmv, flv, webm, m4v, mpg, mpeg, ts, 3gp, ogv), `audio` (mp3, wav, flac, aac, ogg, m4a, wma, opus, aiff, alac, mid, midi), `documents` (pdf, doc, docx, odt, rtf, txt, md, tex, pages, xps), `spreadsheets` (xls, xlsx, ods, csv, tsv, numbers), `presentations` (ppt, pptx, odp, key), `databases` (db, sqlite, sqlite3, mdb, accdb, dbf, parquet), `design` (psd, ai, indd, xcf, sketch, fig, afdesign, afphoto, cdr), `roms` (gba, gb, gbc, nds, n64, z64, nes, snes, smc, sfc), `data-logs` (log, jsonl, ndjson, dat), `config` (ini, cfg, conf, properties, env, plist, reg), `shortcuts` (lnk, url, webloc, desktop), `certificates` (cer, crt, pem, pfx, p12, key), `email` (eml, msg, mbox, ost, pst), `calendars` (ics, vcf), `vm` (ova, ovf, vbox, vmx), `playlists` (m3u, m3u8). Resolve conflicts by keeping an extension in exactly one category (for example `ts` is videos, not code; `md` is documents).

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p organizer-core --test catalog`
Expected: 3 passed.

- [ ] **Step 5: Commit**

`git add -A; git commit -m "feat(core): embedded file-type catalog with validation"`

---

### Task 2: Catalog precedence and user overrides

**Files:**
- Modify: `crates/organizer-core/src/config.rs` (add `filetypes` to `Config`)
- Modify: `crates/organizer-core/src/rules.rs` (`compile`)
- Create: `crates/organizer-core/tests/catalog_rules.rs`

**Interfaces:**
- Consumes: `Catalog::builtin()`, `Category`.
- Produces: `Config.filetypes: BTreeMap<String, String>`; `rules::compile` output order = user rules, override rules (sorted by extension), catalog category rules (catalog order).
- Produces (test helper): `rules::compile(&cfg, &policy) -> Result<RuleSet>` keeps its signature.

- [ ] **Step 1: Write the failing test**

```rust
// crates/organizer-core/tests/catalog_rules.rs
use organizer_core::config::{Config, RuleConfig, Settings};
use organizer_core::plan;
use organizer_core::rules;
use organizer_core::safety::SafetyPolicy;
use organizer_core::scan;
use std::collections::BTreeMap;
use std::path::Path;

fn compile(cfg: &Config) -> rules::RuleSet {
    rules::compile(cfg, &SafetyPolicy::from_settings(&Settings { protect_system: false, ..Default::default() })).unwrap()
}

#[test]
fn catalog_fills_extensions_no_user_rule_claims() {
    let cfg = Config::default();
    let rs = compile(&cfg);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("game.apk"), "x").unwrap();
    std::fs::write(dir.path().join("clip.srt"), "x").unwrap();
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    let scanned = scan::scan(dir.path(), &policy, &[], &[]).unwrap();
    let p = plan::build(dir.path(), &scanned, &rs, cfg.settings.conflict);
    let dests: Vec<String> = p.actions.iter().filter_map(|a| match a {
        organizer_core::plan::Action::Move { dst, .. } => Some(dst.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned()),
        _ => None,
    }).collect();
    assert!(dests.contains(&"Apps".to_string()), "{dests:?}");
    assert!(dests.contains(&"Subtitles".to_string()), "{dests:?}");
}

#[test]
fn user_rule_wins_over_catalog() {
    let mut cfg = Config::default();
    cfg.rules.insert(0, RuleConfig { name: "Mine".into(), extensions: vec!["apk".into()], destination: "MyApps".into(), ..Default::default() });
    let rs = compile(&cfg);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("game.apk"), "x").unwrap();
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    let scanned = scan::scan(dir.path(), &policy, &[], &[]).unwrap();
    let p = plan::build(dir.path(), &scanned, &rs, cfg.settings.conflict);
    match &p.actions[0] {
        organizer_core::plan::Action::Move { dst, rule, .. } => {
            assert_eq!(rule, "Mine");
            assert!(dst.starts_with(dir.path().join("MyApps")));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn override_replaces_catalog_destination() {
    let mut cfg = Config::default();
    cfg.filetypes = BTreeMap::from([("srt".to_string(), "Documents/Subtitles".to_string())]);
    let rs = compile(&cfg);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.srt"), "x").unwrap();
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    let scanned = scan::scan(dir.path(), &policy, &[], &[]).unwrap();
    let p = plan::build(dir.path(), &scanned, &rs, cfg.settings.conflict);
    match &p.actions[0] {
        organizer_core::plan::Action::Move { dst, .. } => assert!(dst.starts_with(dir.path().join("Documents").join("Subtitles"))),
        other => panic!("{other:?}"),
    }
}

#[test]
fn empty_override_leaves_file_alone() {
    let mut cfg = Config::default();
    cfg.filetypes = BTreeMap::from([("torrent".to_string(), String::new())]);
    let rs = compile(&cfg);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.torrent"), "x").unwrap();
    let policy = SafetyPolicy::from_settings(&cfg.settings);
    let scanned = scan::scan(dir.path(), &policy, &[], &[]).unwrap();
    let p = plan::build(dir.path(), &scanned, &rs, cfg.settings.conflict);
    assert!(p.actions.is_empty(), "{:?}", p.actions);
}

#[test]
fn filetypes_section_roundtrips_toml() {
    let mut cfg = Config::default();
    cfg.filetypes = BTreeMap::from([("apk".to_string(), "Apps".to_string()), ("iso".to_string(), String::new())]);
    let text = cfg.to_toml().unwrap();
    assert!(text.contains("[filetypes]"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("organizer.toml");
    std::fs::write(&path, text).unwrap();
    let back = Config::load(&path).unwrap();
    assert_eq!(back.filetypes, cfg.filetypes);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p organizer-core --test catalog_rules`
Expected: FAIL - no field `filetypes`.

- [ ] **Step 3: Implement**

`config.rs`: `#[serde(default)] pub filetypes: BTreeMap<String, String>` on `Config`, included in `Default`/`to_toml` output as `[filetypes]` (empty table omitted when empty is acceptable only if `from_toml` still parses the field). Accept both absolute-safe relative names; reject absolute destinations at compile time as today.

`rules.rs::compile`: keep user rules first. Normalise override keys with `trim().trim_start_matches('.').to_ascii_lowercase()`. Build a `HashSet<String>` of disabled/overridden extensions. Append one `RuleConfig`-shaped rule per non-empty override (`name = format!("Override: {ext}")`, `extensions = [ext]`, `destination = value`), sorted by extension. Then append one rule per catalog category whose extensions exclude every overridden extension (`name = format!("Catalog: {label}")`, `extensions = remaining`, `destination = category.destination`). Compile them through `compile_rule` so validation is shared. Catalog destinations that are protected must produce `Error::Rule`, not panic.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p organizer-core --test catalog_rules` then `cargo test --workspace`
Expected: all pass.

- [ ] **Step 5: Commit**

`git commit -am "feat(core): catalog rules fill gaps, user rules win, [filetypes] overrides"`

---

### Task 3: Journal size and origin fields

**Files:**
- Modify: `crates/organizer-core/src/journal.rs`
- Modify: `crates/organizer-core/src/execute.rs`
- Modify: `crates/organizer-core/src/watch.rs`
- Modify: `crates/organizer-core/tests/execute_journal.rs`

**Interfaces:**
- Produces: `OpRecord.size: Option<u64>`, `OpRecord.origin: Option<String>` (both serde-default).
- Produces: `Journal::create_tagged(runs_dir: &Path, run_id: &str, root: &Path, origin: Option<&str>) -> Result<Journal>`; `create` delegates with `None`.
- Produces: executed moves/recycles record `size = metadata.len()` when metadata is available.

- [ ] **Step 1: Write the failing test**

Add to `crates/organizer-core/tests/execute_journal.rs`:

```rust
#[test]
fn move_and_recycle_records_carry_size() {
    // existing test helpers: cfg with protect_system=false, write(), run_execute()
    // 1. write a 1234-byte file, execute a Move plan, read the journal.
    // 2. assert the "move" record has size == Some(1234).
    // 3. assert run_start has origin == None.
}

#[test]
fn legacy_journal_without_new_fields_still_parses() {
    let raw = r#"{"seq":1,"ts":"2026-01-01T00:00:00.000Z","op":"run_start","status":"info","detail":"C:\\x","path":"C:\\x"}
{"seq":2,"ts":"2026-01-01T00:00:01.000Z","op":"move","status":"done","src":"C:\\x\\a.jpg","dst":"C:\\x\\Images\\a.jpg"}
{"seq":3,"ts":"2026-01-01T00:00:02.000Z","op":"run_end","status":"completed"}"#;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("legacy.jsonl");
    std::fs::write(&p, raw).unwrap();
    let recs = organizer_core::journal::read_records(&p).unwrap();
    assert_eq!(recs.len(), 3);
    assert!(recs[1].size.is_none());
}
```

- [ ] **Step 2: Run to fail**

Run: `cargo test -p organizer-core --test execute_journal`
Expected: compile error `no field size`.

- [ ] **Step 3: Implement**

Add both fields to `OpRecord` with `#[serde(default, skip_serializing_if = "Option::is_none")]`. `Journal::create` calls `create_tagged(..., None)`; `create_tagged` writes `origin` on `run_start`. In `execute`, extend `move_record` with `size: Option<u64>` and pass `Some(md.len())` where metadata was read (move path and cross-volume path). In `handle_delete`, read `fs::symlink_metadata(path)` before recycling and set `rec.size`; leave `None` on failure. `copy_verify_delete` receives the size it already knows. `watch::organize_once` passes `Some("watch")` as origin.

- [ ] **Step 4: Run to pass**

Run: `cargo test --workspace`
Expected: all pass, existing journal/undo tests unchanged.

- [ ] **Step 5: Commit**

`git commit -am "feat(core): journal records size and run origin (additive, legacy-safe)"`

---

### Task 4: Analytics module

**Files:**
- Create: `crates/organizer-core/src/analytics.rs`
- Modify: `crates/organizer-core/src/lib.rs`
- Create: `crates/organizer-core/tests/analytics.rs`

**Interfaces:**
- Produces:
```rust
pub struct Analytics { pub days: u32, pub totals: Totals, pub previous: Option<Totals>,
    pub daily: Vec<DayPoint>, pub categories: Vec<CategoryUsage>,
    pub bytes_complete: bool, pub runs_without_size: u64 }
pub struct Totals { pub moves: u64, pub bytes: u64, pub runs: u64, pub errors: u64,
    pub recycled: u64, pub recycled_bytes: u64, pub undos: u64, pub watch_runs: u64 }
pub struct DayPoint { pub date: String, pub moves: u64, pub bytes: u64, pub runs: u64 }
pub struct CategoryUsage { pub label: String, pub moves: u64, pub bytes: u64 }
pub fn compute(data_dir: &Path, days: u32) -> Result<Analytics>;
pub fn compute_at(data_dir: &Path, days: u32, now: chrono::DateTime<chrono::Utc>) -> Result<Analytics>;
```
- Consumes: `journal::read_records`, `OpRecord.{ts,op,status,size,src,dst,path,origin}`.

- [ ] **Step 1: Write the failing test**

`tests/analytics.rs` writes journals by hand with helper `write_run(dir, id, root, lines)` and a fixed `now = Utc.with_ymd_and_hms(2026, 11, 19, 12, 0, 0)`. Assertions:

```rust
#[test]
fn counts_moves_bytes_and_categories() {
    // run A (2 days ago): move 2 files (sizes 100, 300) into Images and Audio
    // run B (today): move 1 file (size 50) into Apps, 1 error, 1 recycle (size 40)
    // assert totals.moves == 3, totals.bytes == 450, totals.runs == 2,
    // totals.errors == 1, totals.recycled == 1, totals.recycled_bytes == 40,
    // categories[0].label == "Images" (2? no: 1) - assert sorted by moves desc,
    // daily has `days` entries and today's bucket has moves == 1.
}

#[test]
fn undone_moves_do_not_count() {
    // run A: 2 moves then undo_move for one; assert moves == 1 and bytes exclude it,
    // totals.undos == 1
}

#[test]
fn legacy_runs_count_files_but_not_bytes() {
    // run with moves lacking size; assert moves == 2, bytes == 0, bytes_complete == false,
    // runs_without_size == 1
}

#[test]
fn old_runs_outside_window_are_ignored_and_empty_dir_is_zeroed() {
    // run 40 days old with days = 30; assert totals.runs == 0, daily.len() == 30
}

#[test]
fn corrupt_lines_are_skipped() {
    // journal with a garbled line between valid records; assert Ok and expected moves
}

#[test]
fn watch_origin_counts_watch_runs() {
    // run_start with origin "watch"; assert totals.watch_runs == 1
}
```

- [ ] **Step 2: Run to fail**

Run: `cargo test -p organizer-core --test analytics`
Expected: unresolved import.

- [ ] **Step 3: Implement**

Read `data_dir/runs/*.jsonl` (ignore other files). For each file: parse records line-by-line, skipping unparsable lines (collect a `skipped_lines` count internally, not in the public struct unless needed). Locate the first `run_start`; skip the run if its timestamp is unparsable or older than `now - days` for totals; still feed the previous window (`now - 2*days .. now - days`) into `previous`. Effective moves per run = `move` records with `status == "done"` minus `undo_move` with `status == "done"` (pair by `src`; a missing pair still subtracts from totals, never below zero). Category label = first path component of `dst` relative to the run root (`run_start.path`), else the destination parent's file name, else `"(root)"`. Daily buckets: one `DayPoint` per day from `now-29d` to `now` (UTC dates, `YYYY-MM-DD`), zero-filled. `bytes_complete` = every counted effective move has `size`; `runs_without_size` counts runs contributing moves without size. Sort `categories` by `moves` desc, then label. `compute` = `compute_at(..., Utc::now())`.

- [ ] **Step 4: Run to pass**

Run: `cargo test -p organizer-core --test analytics` and `cargo test --workspace`.

- [ ] **Step 5: Commit**

`git commit -am "feat(core): journal analytics (totals, deltas, daily, categories)"`

---

## Self-Review

- Spec coverage: catalog (Task 1), precedence/overrides (Task 2), journal `size`/`origin` (Task 3), analytics + honest byte handling (Task 4). Cache and invalidation are UI-side and belong to the desktop plan.
- Review Focus mapping: legacy journals (Tasks 3, 4), duplicate extensions (Task 1), empty override (Task 2), undone moves (Task 4), out-of-window and corrupt lines (Task 4).
- Types: `Analytics` field names are used verbatim by the desktop plan.
