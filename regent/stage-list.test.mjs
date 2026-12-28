import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { makeBoardState, readBoard } from "./board.ts";
import { describeListWarning, drawStageDetail, listStageCards, moveStageSelection } from "./stage-list.ts";

/** The board regent holds after it read the sample reply of `hub board --json`, with `changes` laid over it. */
async function readSampleBoard(changes = {}) {
  const sample = JSON.parse(readFileSync(new URL("./testdata/board-sample.json", import.meta.url), "utf8"));
  const state = makeBoardState(() => {});
  await readBoard(async () => ({ stdout: JSON.stringify({ ...sample, ...changes }), stderr: "", code: 0, killed: false }), state);
  return state.last;
}

describe("listStageCards", () => {
  /**
   * `/ql` must list only the active cards, in the board's order, each
   * with the hub's own next step, or the user opens a card of another
   * stage or reads a step the hub never gave.
   */
  test("listStageCards lists one stage with steps", async () => {
    const cards = listStageCards(await readSampleBoard(), "active");

    assert.deepEqual(cards, [
      { key: "DEMO-118", title: "Faster search", next: "wait_worker" },
      { key: "DEMO-7", title: "Slow import", next: "check_stalled (no report for 2h)" },
      { key: "DEMO-9", title: "Log cleanup", next: "start_worker" },
    ]);
  });
});

describe("describeListWarning", () => {
  /**
   * After a failed read `/qr` and `/ql` list old cards, and when `card`
   * fails the hub sends none, so the stage looks empty. The user must
   * read which one happened, and no warning when the cards are current.
   */
  test("describeListWarning says what went unread", async () => {
    const board = await readSampleBoard();
    const unread = await readSampleBoard({ cards: [], problems: ["cards: card: no default vault"] });

    assert.equal(describeListWarning(board, "no vault"), "board not read since 15:06: no vault");
    assert.equal(describeListWarning(unread, null), "cards not read: card: no default vault");
    assert.equal(describeListWarning(board, null), null);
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
