import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { countTreeRows, fillTreeScreen } from "./tree-rows.ts";

/** Pi's key help at 40 columns, which takes five rows. */
const KEY_HELP = ["keys 1", "keys 2", "keys 3", "keys 4", "keys 5"];

/** Returns a line without color codes. */
function stripColors(line) {
  return line.replace(/\x1b\[[0-9;]*m/g, "");
}

/** A search line, `treeRows` tree rows and the list's count row, as Pi draws them. */
function makeBody(treeRows) {
  const tree = Array.from({ length: treeRows }, (_, place) => `tree ${place + 1}`);
  return ["search", ...tree, "(1/30)"];
}

describe("fillTreeScreen", () => {
  /**
   * A 16-row phone must show 13 tree rows, the count row and the
   * one-row key hint. One tree row more pushes the keys off the
   * bottom, and one fewer leaves a row unused.
   */
  test("fits 13 tree rows and the keys", () => {
    const body = makeBody(countTreeRows(16, KEY_HELP.length));

    const rows = fillTreeScreen(body, KEY_HELP, 16).map(stripColors);

    assert.equal(rows.length, 16);
    assert.equal(rows[13], "tree 13");
    assert.equal(rows[14], "(1/30)");
    assert.equal(rows[15], "↑↓ move  ←→ page  Enter go  Esc close");
  });

  /**
   * A 24-row screen must show 17 tree rows, the count row and Pi's
   * key help below a tree longer than the screen. The one-row hint
   * leaves out the branch, copy, label and filter keys, which that
   * help lists.
   */
  test("fits 17 tree rows and Pi's help", () => {
    const body = makeBody(countTreeRows(24, KEY_HELP.length));

    const rows = fillTreeScreen(body, KEY_HELP, 24);

    assert.equal(rows.length, 24);
    assert.equal(rows[17], "tree 17");
    assert.equal(rows[18], "(1/30)");
    assert.deepEqual(rows.slice(19), KEY_HELP);
  });

  /** The screen must fill every row, or the chat shows through below a short tree. */
  test("covers the screen below a short tree", () => {
    const rows = fillTreeScreen(makeBody(2), KEY_HELP, 12);

    assert.equal(rows.length, 12);
    assert.deepEqual(rows.slice(9), ["", "", ""]);
  });
});
