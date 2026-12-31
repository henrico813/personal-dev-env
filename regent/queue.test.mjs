import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { hideSaved, makeBoardState, readBoard } from "./board.ts";
import { cutBoardEntry, drawBoardEntry, drawPipeline } from "./queue.ts";

/** A whole reply of `hub board --json`, with every kind of wait but a fault and a card in each stage. */
const SAMPLE = JSON.parse(readFileSync(new URL("./testdata/board-sample.json", import.meta.url), "utf8"));

/** A run that printed `value` as JSON and exited 0. */
const makeJsonRun = (value) => ({ stdout: JSON.stringify(value), stderr: "", code: 0, killed: false });

/** The board regent holds after it read `reply`, as `drawPipeline` takes it. */
async function readBoardFrom(reply) {
  const state = makeBoardState(() => {});
  await readBoard(async () => makeJsonRun(reply), state);
  return state.last;
}

/** A wait of `kind` with no card, session or time, and `fields` laid over it. */
const makeWait = (kind, fields) => ({ id: `${kind}:1`, kind, number: null, text: "", card: null, session: null, asked_at: null, answer_with: "", ...fields });

/** A run that failed with `stderr` and exit 1. */
const makeFailedRun = (stderr) => ({ stdout: "", stderr, code: 1, killed: false });

/** Cuts ASCII text to `width` columns with `~` in the last one, as pi-tui does. */
const cutAscii = (text, width) => (text.length <= width ? text : `${text.slice(0, width - 1)}~`);

describe("drawBoardEntry", () => {
  /** A failed read leaves the last board in place, so without this line the user would take old rows for the current ones. */
  test("drawBoardEntry says when read failed", async () => {
    const runs = [makeJsonRun(SAMPLE), makeFailedRun("hub: no vault\n")];
    const state = makeBoardState(() => {});
    await readBoard(async () => runs.shift(), state);
    await readBoard(async () => runs.shift(), state);

    const lines = drawBoardEntry(state, cutAscii);

    assert.deepEqual(lines.slice(0, 2), ["board not read since 15:06: no vault", "NEEDS YOU (9) /q"]);
  });

  /** `/q` stops listing a question once its answer is saved, so `/board` must stop counting it before the next read. */
  test("drawBoardEntry leaves out answered questions", async () => {
    const state = makeBoardState(() => {});
    await readBoard(async () => makeJsonRun(SAMPLE), state);

    hideSaved(state, SAMPLE.questions[1]);
    const lines = drawBoardEntry(state, cutAscii);

    assert.deepEqual(lines.slice(0, 4), [
      "NEEDS YOU (8) /q",
      "  apv A1c57b6 demo #358 merge (3h12m le~",
      "  Q1  DEMO-102 Old logs: delete them ea~",
      "  Q3  pr-143-review Title ok?",
    ]);
  });

  /**
   * A failed wait read empties the list, and a count of 0 would tell
   * the user nothing waits. The heading must say why, and the hub's
   * problem line must show whole above the blocks.
   */
  test("drawBoardEntry shows why waits went unread", async () => {
    const reply = { ...SAMPLE, waits: [], waiting_count: 0, problems: ["waits: bad JSON"] };
    const state = makeBoardState(() => {});
    await readBoard(async () => makeJsonRun(reply), state);

    const lines = drawBoardEntry(state, cutAscii);

    assert.deepEqual(lines.slice(0, 3), ["! waits: bad JSON", "NEEDS YOU (waits not read: bad JSON)", "ACTIVE (3/2 · 1 working)"]);
  });

  /**
   * Before the first good read `/board` must say why it shows no board,
   * not fail with nothing drawn. A failed first read must give its
   * reason, since waiting does not fix one such as `update hub`.
   */
  test("drawBoardEntry explains missing board", async () => {
    const cases = [
      { id: "no read ended", run: null, line: "board not read yet; try again soon" },
      { id: "first read failed", run: makeFailedRun("hub: no vault\n"), line: "board not read: no vault" },
    ];

    for (const { id, run, line } of cases) {
      const state = makeBoardState(() => {});
      if (run !== null) await readBoard(async () => run, state);

      assert.deepEqual(drawBoardEntry(state, cutAscii), [line], id);
    }
  });
});

describe("drawPipeline", () => {
  /**
   * `/board` must show everything that waits and every card in work
   * from the one reply regent already holds. `drawPipeline` gets no way
   * to run a command, so it cannot make the phone wait on a process.
   */
  test("drawPipeline draws four blocks from reply", async () => {
    const board = await readBoardFrom(SAMPLE);

    const lines = drawPipeline(board, 40, cutAscii);

    assert.deepEqual(lines, [
      "NEEDS YOU (9) /q",
      "  apv A1c57b6 demo #358 merge (3h12m le~",
      "  Q1  DEMO-102 Old logs: delete them ea~",
      "  Q2  DEMO-31 Push now?",
      "  Q3  pr-143-review Title ok?",
      "  tab docs-fix needs the API key",
      "  tab infra-notes blocked, waits for yo~",
      "  card DEMO-7 Slow import",
      "  rev 2 to review (below)",
      "ACTIVE (3/2 · 1 working)",
      "  wkr  DEMO-118 tests pass",
      "  you  DEMO-7 no report for 2h (check_s~",
      "  none DEMO-9 start worker",
      "IN REVIEW (3/12 · 1 fails)",
      "  !  DEMO-12 PR #336 fails",
      "  ok DEMO-14 PR #348",
      "  ok DEMO-15 PR #351",
      "QUEUE (3 todo · 2 ready)",
      "  rdy DEMO-20 Export to CSV",
      "  rdy DEMO-21 Sort by date",
    ]);
  });

  /**
   * The user reads `/board` on a 40-column phone, where one wrapped
   * line breaks the rows below it. The QUEUE heading gives up the word
   * `todo` to fit, so its three counts stay whole.
   */
  test("drawPipeline fits 40 columns", async () => {
    const long = "a text much longer than a phone's forty columns can show";
    const widest = {
      ...SAMPLE,
      waiting_count: 999,
      waits: SAMPLE.waits.map((wait) => ({ ...wait, text: long })),
      active: { count: 999, limit: 999, working: 999 },
      in_review: { count: 999, limit: 999, failing: 999 },
      todo: { count: 999, ready: 999, queued: 999, items: [] },
      cards: SAMPLE.cards.map((card) => ({ ...card, title: long, next_detail: long })),
    };

    const lines = drawPipeline(await readBoardFrom(widest), 40, cutAscii);

    assert.deepEqual(lines.filter((line) => line.length > 40), []);
    assert.ok(lines.includes("QUEUE (999 · 999 ready · 999 queued)"), lines.join("\n"));
  });

  /**
   * A newer hub can send a next step regent has no short word for. The
   * row must show `you` when the step is the user's, then the detail
   * and the hub's word last, so a cut at 40 columns keeps the reason.
   */
  test("drawPipeline shows unknown next word", async () => {
    const [card] = SAMPLE.cards;
    const unknown = { ...card, next: "rebase_branch", next_detail: "behind main", needs_owner: true };

    const lines = drawPipeline(await readBoardFrom({ ...SAMPLE, cards: [unknown] }), 40, cutAscii);

    assert.ok(lines.includes("  you DEMO-118 behind main (rebase_bran~"), lines.join("\n"));
  });

  /** QUEUE lists five cards at most, so its last line must count the ready cards it left out. */
  test("drawPipeline counts ready cards not listed", async () => {
    const [card] = SAMPLE.cards;
    const ready = Array.from({ length: 7 }, (_item, at) => ({ ...card, key: `DEMO-${at}`, stage: "todo", readiness: "ready" }));
    const reply = { ...SAMPLE, cards: ready, todo: { count: 20, ready: 12, queued: 0, items: [] } };

    const lines = drawPipeline(await readBoardFrom(reply), 40, cutAscii);

    assert.deepEqual(lines.slice(-3), ["  rdy DEMO-3 Faster search", "  rdy DEMO-4 Faster search", "  ... (+7 ready, /qt)"]);
  });

  /**
   * Queued cards start first, so QUEUE must list them first in queue order with their places,
   * then the ready cards not queued, and count a queued card that is ready only once.
   */
  test("drawPipeline lists queued first, counts ready once", async () => {
    const todo = { count: 3, ready: 2, queued: 2, queue_state: "paused", items: ["DEMO-22", "DEMO-21", "DEMO-20"] };

    const lines = drawPipeline(await readBoardFrom({ ...SAMPLE, todo }), 40, cutAscii);

    assert.deepEqual(lines.slice(-4), [
      "QUEUE (3 todo · 2 ready · 2 queued)",
      "  q1  DEMO-22 Share a search",
      "  q2  DEMO-21 Sort by date",
      "  rdy DEMO-20 Export to CSV",
    ]);
  });

  /**
   * QUEUE lists five cards at most, so its last line must count the queued and the ready cards it left out.
   * A ready queued card counts only as queued, or the user looks for ready cards that are not there.
   */
  test("drawPipeline counts unlisted queued and ready", async () => {
    const [card] = SAMPLE.cards;
    const cards = Array.from({ length: 9 }, (_item, at) => ({ ...card, key: `DEMO-${at}`, stage: "todo", readiness: "ready" }));
    const todo = { count: 9, ready: 9, queued: 7, queue_state: "paused", items: cards.map((row) => row.key) };

    const lines = drawPipeline(await readBoardFrom({ ...SAMPLE, cards, todo }), 40, cutAscii);

    assert.deepEqual(lines.slice(-2), ["  q5  DEMO-4 Faster search", "  ... (+2 queued, +2 ready, /qt)"]);
  });

  /**
   * Proposals are answered on a screen of their own, so NEEDS YOU must
   * count them in one row, not list each. The hub sends no such wait
   * yet, so only this test draws the row.
   */
  test("drawPipeline folds proposals into one row", async () => {
    const tab = makeWait("tab", { session: "docs-fix", text: "needs the API key" });
    const waits = [makeWait("proposal", { id: "proposal:1" }), tab, makeWait("proposal", { id: "proposal:2" })];

    const lines = drawPipeline(await readBoardFrom({ ...SAMPLE, waits, waiting_count: 3 }), 40, cutAscii);

    assert.deepEqual(lines.slice(0, 4), ["NEEDS YOU (3) /q", "  ref 2 proposals (/qg)", "  tab docs-fix needs the API key", "ACTIVE (3/2 · 1 working)"]);
  });

  /**
   * A newer hub can send a kind of wait regent has no short word for.
   * The read must keep it and its row must show the hub's word, or
   * the count names a wait the user cannot find.
   */
  test("drawPipeline shows unknown wait kind", async () => {
    const waits = [makeWait("handoff", { session: "release-run", text: "needs a new owner" })];

    const lines = drawPipeline(await readBoardFrom({ ...SAMPLE, waits, waiting_count: 1 }), 40, cutAscii);

    assert.equal(lines[1], "  handoff release-run needs a new owner");
  });

  /** When `card board` fails the hub sends no limit, and the heading must not read `3/null`. */
  test("drawPipeline leaves out an unknown limit", async () => {
    const reply = { ...SAMPLE, active: { count: 3, limit: null, working: 1 } };

    const lines = drawPipeline(await readBoardFrom(reply), 40, cutAscii);

    assert.ok(lines.includes("ACTIVE (3 · 1 working)"), lines.join("\n"));
  });
});

describe("cutBoardEntry", () => {
  /** The user reads the hub on a 40-column phone, where a wrapped line breaks the list. */
  test("cutBoardEntry cuts lines to 40 columns", () => {
    const row = "  you DEMO-118 behind main, rebase it first (rebase_branch)";

    const lines = cutBoardEntry(["NEEDS YOU (9) /q", row], 80, cutAscii);

    assert.deepEqual(lines, ["NEEDS YOU (9) /q", "  you DEMO-118 behind main, rebase it f~"]);
  });
});
