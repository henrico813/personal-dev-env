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

describe("countTreeRows with fillTreeScreen", () => {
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
   * key help below a list with more rows than fit. A user who gets
   * the one-row hint there loses the list of the branch, copy, label
   * and filter keys.
   */
  test("fits 17 tree rows and Pi's help", () => {
    const body = makeBody(countTreeRows(24, KEY_HELP.length));

    const rows = fillTreeScreen(body, KEY_HELP, 24);

    assert.equal(rows.length, 24);
    assert.equal(rows[17], "tree 17");
    assert.equal(rows[18], "(1/30)");
    assert.deepEqual(rows.slice(19), KEY_HELP);
  });

  /**
   * Pi's key help must replace the one-row hint from 20 rows up,
   * where it leaves the list 13 rows. A lower limit crowds the tree
   * on a phone, and a higher one hides keys the screen has room for.
   */
  test("switches to Pi's help at 20 rows", () => {
    const bodyAt19 = makeBody(countTreeRows(19, KEY_HELP.length));
    const bodyAt20 = makeBody(countTreeRows(20, KEY_HELP.length));

    const rowsAt19 = fillTreeScreen(bodyAt19, KEY_HELP, 19).map(stripColors);
    const rowsAt20 = fillTreeScreen(bodyAt20, KEY_HELP, 20);

    assert.equal(rowsAt19[17], "(1/30)");
    assert.equal(rowsAt19[18], "↑↓ move  ←→ page  Enter go  Esc close");
    assert.equal(rowsAt20[14], "(1/30)");
    assert.deepEqual(rowsAt20.slice(15), KEY_HELP);
  });

  /** The screen must fill every row, or the chat shows through below a short tree. */
  test("covers the screen below a short tree", () => {
    const rows = fillTreeScreen(makeBody(2), KEY_HELP, 12);

    assert.equal(rows.length, 12);
    assert.deepEqual(rows.slice(9), ["", "", ""]);
  });
});
