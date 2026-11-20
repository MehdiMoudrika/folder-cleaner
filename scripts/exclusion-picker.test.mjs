import assert from "node:assert/strict";
import test from "node:test";

import {
  clearSelection,
  createPickerState,
  isExcluded,
  mergeExcluded,
  samePath,
  selectAllVisible,
  selectedCount,
  selectedPaths,
  toggleFolder,
  toggleParent,
  visibleFolders,
} from "../ui/app/exclusion-model.js";

const parent = String.raw`C:\Projects`;
const folders = [
  { name: "Alpha", path: String.raw`C:\Projects\Alpha` },
  { name: "beta", path: String.raw`C:\Projects\beta` },
  { name: "hidden", path: String.raw`C:\Projects\hidden`, hidden: true },
  { name: "system", path: String.raw`C:\Projects\system`, system: true },
  { name: "Excluded", path: String.raw`C:\Projects\Excluded` },
];

function state(overrides = {}) {
  return createPickerState({
    parent,
    folders,
    excluded: [String.raw`C:\Projects\Excluded`],
    ...overrides,
  });
}

test("select all ticks visible, not-already-excluded folders and never the parent", () => {
  const model = state();
  selectAllVisible(model);
  assert.deepEqual([...model.selected].sort(), [
    String.raw`C:\Projects\Alpha`,
    String.raw`C:\Projects\beta`,
  ]);
  assert.equal(model.parentSelected, false);
  assert.equal(selectedCount(model), 2);
});

test("hidden and system folders appear only when the toggle is on", () => {
  const model = state();
  assert.equal(visibleFolders(model).length, 3);
  model.showHidden = true;
  assert.equal(visibleFolders(model).length, 5);
  selectAllVisible(model);
  assert.equal(model.selected.size, 4);
});

test("filtering never clears an existing tick and select-all only covers visible rows", () => {
  const model = state();
  toggleFolder(model, String.raw`C:\Projects\Alpha`, true);
  model.filter = "beta";
  assert.deepEqual(
    visibleFolders(model).map((folder) => folder.name),
    ["beta"],
  );
  assert.equal(model.selected.has(String.raw`C:\Projects\Alpha`), true);
  selectAllVisible(model);
  assert.equal(model.selected.has(String.raw`C:\Projects\beta`), true);
  assert.equal(model.selected.has(String.raw`C:\Projects\Alpha`), true);
  assert.equal(selectedCount(model), 2);
});

test("already-excluded rows cannot be toggled and are not counted", () => {
  const model = state();
  assert.equal(isExcluded(model, "c:\\projects\\excluded\\"), true);
  toggleFolder(model, String.raw`C:\Projects\Excluded`, true);
  assert.equal(model.selected.has(String.raw`C:\Projects\Excluded`), false);
  const merged = mergeExcluded(model.folders.map((f) => f.path), selectedPaths(model));
  assert.equal(merged.filter((path) => samePath(path, String.raw`C:\Projects\Excluded`)).length, 1);
});

test("parent row is separate from select all and disabled when it covers an active root", () => {
  const model = state({ coversActiveRoots: [String.raw`C:\Projects\Alpha`] });
  selectAllVisible(model);
  assert.equal(model.parentSelected, false);
  toggleParent(model, true);
  assert.equal(model.parentSelected, false);
  assert.equal(selectedPaths(model).includes(parent), false);
  clearSelection(model);
  assert.equal(selectedCount(model), 0);
});

test("parent can be added when it is not excluded or blocked", () => {
  const model = state();
  toggleParent(model, true);
  assert.deepEqual(selectedPaths(model), [parent]);
  toggleParent(model, false);
  assert.equal(selectedCount(model), 0);
});

test("merge dedupes case and trailing separators while preserving existing order", () => {
  const existing = [String.raw`C:\Projects\Foo`, String.raw`C:\Projects\Keep`];
  const merged = mergeExcluded(existing, [
    "c:\\projects\\foo\\",
    String.raw`C:\Projects\Bar`,
    String.raw`C:\Projects\Keep`,
    "C:\\Projects\\Bar\\",
  ]);
  assert.deepEqual(merged, [
    String.raw`C:\Projects\Foo`,
    String.raw`C:\Projects\Keep`,
    String.raw`C:\Projects\Bar`,
  ]);
});

test("merge dedupes verbatim and UNC forms", () => {
  const existing = [String.raw`\\?\C:\Projects\Foo`, String.raw`\\?\UNC\server\share\Bar`];
  const merged = mergeExcluded(existing, [
    String.raw`C:\Projects\Foo`,
    String.raw`\\server\share\Bar`,
  ]);
  assert.equal(merged.length, 2);
});

test("clearing resets both parent and child ticks", () => {
  const model = state();
  selectAllVisible(model);
  toggleParent(model, true);
  clearSelection(model);
  assert.equal(model.selected.size, 0);
  assert.equal(model.parentSelected, false);
  assert.equal(selectedCount(model), 0);
});
