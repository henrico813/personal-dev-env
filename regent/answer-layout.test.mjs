import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { layOutAnswer } from "./answer-layout.ts";

/** Twelve rows of question text, more than a 16-row phone shows beside the other rows. */
const TEXT = Array.from({ length: 12 }, (_, place) => `text ${place + 1}`);
const TOP = ["DEMO-1 card", "Rules adapter title"];
const BOTTOM = ["a  No", "b  Yes", "If no reply: keeps A", "keys"];

describe("layOutAnswer", () => {
  test("middle scroll marks text above and below", () => {
    const parts = { top: TOP, text: TEXT, bottom: BOTTOM };

    const { rows, scroll } = layOutAnswer(parts, 1, 16);

    // 16 rows less 2 top and 4 bottom leave 10: 9 text rows and the marker.
    assert.deepEqual(rows, [
      ...TOP,
      "text 2", "text 3", "text 4", "text 5", "text 6", "text 7", "text 8", "text 9", "text 10",
      "↑ 1 above  ↓ 2 below",
      ...BOTTOM,
    ]);
    assert.equal(scroll, 1);
  });

  test("text that fits fills the screen with no marker", () => {
    const parts = { top: TOP, text: ["short text"], bottom: BOTTOM };

    const { rows } = layOutAnswer(parts, 0, 16);

    assert.deepEqual(rows.slice(0, 7), [...TOP, "short text", ...BOTTOM]);
    assert.equal(rows.length, 16);
  });

  test("short screen keeps one text row and keys", () => {
    const parts = { top: TOP, text: TEXT, bottom: BOTTOM };

    const { rows } = layOutAnswer(parts, 0, 3);

    // The title and the choices are cut; the keys row stays last.
    assert.deepEqual(rows, ["text 1", "↓ 11 below", "keys"]);
  });
});
