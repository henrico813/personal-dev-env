import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { drawStageDetail, moveStageSelection, readStageCards } from "./stage-list.ts";

/** A run that printed `value` as JSON and exited 0. */
const makeJsonRun = (value) => ({ stdout: JSON.stringify(value), stderr: "", code: 0, killed: false });

/** A run that failed with `stderr` and exit 1. */
const makeFailedRun = (stderr) => ({ stdout: "", stderr, code: 1, killed: false });

/** Two active cards, one with a newest next step and one with none. */
const ACTIVE = {
  "list --stage active --json": makeJsonRun([
    { key: "DEMO-12", title: "Faster search" },
    { key: "DEMO-14", title: "Slow import" },
  ]),
  "show DEMO-12 --json": makeJsonRun({
    sections: {
      Log: "- 2026-11-10 note (hub): next: read plan DEMO-11\n- 2026-11-11 note (hub): next: build the screen",
    },
  }),
  "show DEMO-14 --json": makeJsonRun({ sections: { Log: "- 2026-11-12 active: by hub" } }),
};

/** An exec that answers `card` from `ACTIVE`. */
const makeExec = (runs) => async (_command, args) => runs[args.join(" ")];

describe("readStageCards", () => {
  /** A stage screen must show cards in list order, each with its newest next step. */
  test("readStageCards lists cards with next steps and fallback", async () => {
    const read = await readStageCards(makeExec(ACTIVE), "active");

    assert.deepEqual(read, {
      cards: [
        { key: "DEMO-12", title: "Faster search", next: "build the screen" },
        { key: "DEMO-14", title: "Slow import", next: "no next step" },
      ],
      error: null,
    });
  });

  /** A failed list read must say why, not show an empty queue as if it were empty. */
  test("readStageCards reports a failed list read", async () => {
    const read = await readStageCards(makeExec({ "list --stage in-review --json": makeFailedRun("card: no default vault\n") }), "in-review");

    assert.deepEqual(read, { cards: [], error: "card: no default vault" });
  });
});

describe("moveStageSelection", () => {
  /** Moving past an end must stay on that end, as vim does, not wrap to the other. */
  test("moveStageSelection stays inside the list", () => {
    assert.equal(moveStageSelection(0, "k", 3), 0);
    assert.equal(moveStageSelection(2, "j", 3), 2);
  });

  /** j and k must move one card, the way through a queue. */
  test("moveStageSelection moves by one with j and k", () => {
    assert.equal(moveStageSelection(0, "j", 3), 1);
    assert.equal(moveStageSelection(2, "k", 3), 1);
  });

  /** g and G must jump to the first and last card, the vim way through a long queue. */
  test("moveStageSelection jumps with g and G", () => {
    assert.equal(moveStageSelection(2, "g", 3), 0);
    assert.equal(moveStageSelection(0, "G", 3), 2);
  });
});

describe("drawStageDetail", () => {
  /** The user reads the hub on a 40-column phone, where a wrapped line breaks the detail. */
  test("drawStageDetail cuts lines to 40 columns", () => {
    const cutAscii = (text, width) => (text.length <= width ? text : `${text.slice(0, width - 1)}~`);
    const card = { key: "DEMO-12", title: "Faster search and a very long title here", next: "build the screen" };

    assert.deepEqual(drawStageDetail(card, "active", 80, cutAscii), [
      "DEMO-12 Faster search and a very long t~",
      "stage: active",
      "next: build the screen",
    ]);
  });

  /** A narrower screen must cut at its own width, not always at 40. */
  test("drawStageDetail cuts lines to a narrower width", () => {
    const cutAscii = (text, width) => (text.length <= width ? text : `${text.slice(0, width - 1)}~`);
    const card = { key: "DEMO-12", title: "Faster search", next: "build the screen" };

    assert.deepEqual(drawStageDetail(card, "active", 20, cutAscii), [
      "DEMO-12 Faster sear~",
      "stage: active",
      "next: build the scr~",
    ]);
  });
});
