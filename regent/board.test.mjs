import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { describeQuestionCount, describeWaitingSessions, drawStrip, hideSaved, listVisibleQuestions, makeBoardState, readBoard, showWaitingCount } from "./board.ts";

/** The sample `hub board --json` reply, with one question on DEMO-102 and two waiting sessions. */
const SAMPLE = readFileSync(new URL("./testdata/board-sample.json", import.meta.url), "utf8");

/** Paints nothing, so rows compare as plain text. */
const paintNothing = (_kind, text) => text;

/** Cuts ASCII text to `width` columns with `~` in the last one, as pi-tui does. */
const cutAscii = (text, width) => (text.length <= width ? text : `${text.slice(0, width - 1)}~`);

/** A `hub board --json` run that printed `stdout` and exited 0. */
const makeExitZeroRun = (stdout) => ({ stdout, stderr: "", code: 0, killed: false });

/** An exec that gives the next of `runs` on each call. */
const makeExecFromRuns = (runs) => async () => runs.shift();

/** A state read once from `reply`, as after the extension's first read. */
async function readState(reply = SAMPLE) {
  const state = makeBoardState(() => {});
  await readBoard(makeExecFromRuns([makeExitZeroRun(reply)]), state);
  return state;
}

describe("drawStrip", () => {
  /** The strip must fit a phone's 40 columns with short words, use the board's words when wider, and keep six rows. */
  test("drawStrip fills six rows per width", async () => {
    const state = await readState();
    const cases = [
      { width: 40, first: "/q 1 · tab 2 · act 26/16 · rev 6/12 !" },
      { width: 80, first: "/q 1 · tab 2 · active 26, max 16 · 2 working · in review 6, max 12 · 1 PR fails" },
    ];

    for (const { width, first } of cases) {
      const rows = drawStrip(state, width, paintNothing, cutAscii);
      const question = cutAscii("DEMO-102 Old logs: delete them each night?", width);
      assert.deepEqual(rows, [first, question, "15:05 DEMO-118 Faster search: report", "", "", ""], `width ${width}`);
    }
  });

  /**
   * A cut first row loses the `!` that says a pull request fails, so at
   * a phone's 40 columns the row must fit even with every count at two
   * digits. With nothing waiting it shows both counters at 0 there.
   */
  test("drawStrip first row fits 40 columns", async () => {
    const sample = JSON.parse(SAMPLE);
    const [question] = sample.questions;
    const twoDigits = {
      ...sample,
      questions: Array.from({ length: 12 }, (_item, at) => ({ ...question, card_number: at + 1 })),
      waiting_sessions: Array.from({ length: 10 }, (_item, at) => ({ name: `demo-${at}`, why: "blocked" })),
      active: { count: 26, limit: 16, working: 2 },
      in_review: { count: 12, limit: 12, failing: 1 },
    };
    const none = { ...sample, questions: [], waiting_sessions: [] };
    const cases = [
      { id: "two digits", reply: twoDigits, first: "/q 12 · tab 10 · act 26/16 · rev 12/12 !" },
      { id: "none", reply: none, first: "/q 0 · tab 0 · act 26/16 · rev 6/12 !" },
    ];

    for (const { id, reply, first } of cases) {
      const state = await readState(JSON.stringify(reply));

      const [row] = drawStrip(state, 40, paintNothing, (text) => text);

      assert.equal(row, first, id);
      assert.ok(row.length <= 40, `${id}: ${row.length} columns`);
    }
  });

  /**
   * With no question and no tab wait, the wide row must say so in the
   * board's own words, not in two zero counters the user has to decode.
   */
  test("drawStrip says nothing waits when wide", async () => {
    const reply = { ...JSON.parse(SAMPLE), questions: [], waiting_sessions: [], in_review: { count: 6, limit: 12, failing: 0 } };
    const state = await readState(JSON.stringify(reply));

    const [first] = drawStrip(state, 80, paintNothing, (text) => text);

    assert.equal(first, "nothing waits on you · active 26, max 16 · 2 working · in review 6, max 12");
  });

  /**
   * `/q` stops listing a question once its answer is saved, before the
   * next read. The strip's `/q` number must drop with it, or the strip
   * counts a question the user cannot find in `/q`.
   */
  test("drawStrip counts only questions /q lists", async () => {
    const state = await readState();
    const [question] = JSON.parse(SAMPLE).questions;

    hideSaved(state, question);
    const [first] = drawStrip(state, 40, paintNothing, cutAscii);

    assert.match(first, /^\/q 0 · tab 2 /);
  });

  /** `hub board --json` gives up to five events, and the strip has room for the four newest. */
  test("drawStrip shows four newest of five events", async () => {
    const events = ["15:05", "15:04", "15:03", "15:02", "15:01"].map((time) => ({ time, text: `event at ${time}` }));
    const state = await readState(JSON.stringify({ ...JSON.parse(SAMPLE), events }));

    const rows = drawStrip(state, 40, paintNothing, cutAscii);

    assert.deepEqual(rows.slice(2), ["15:05 event at 15:05", "15:04 event at 15:04", "15:03 event at 15:03", "15:02 event at 15:02"]);
  });

  /**
   * After `hub away` the user must see that they are away and since
   * when, on a phone's 40 columns. The strip must stay six rows, or the
   * chat on a small screen loses a line, so the oldest of four events
   * gives way. An away that began on an earlier day shows its date, as
   * `hub status` does.
   */
  test("drawStrip shows away in six rows", async () => {
    const events = ["15:05", "15:04", "15:03", "15:02"].map((time) => ({ time, text: `event at ${time}` }));
    const board = { ...JSON.parse(SAMPLE), events };
    const now = () => new Date(2026, 11, 23, 11, 0).getTime();
    const cases = [
      { id: "today", since: new Date(2026, 11, 23, 10, 22, 5), top: "away 10:22" },
      { id: "earlier day", since: new Date(2026, 11, 13, 17, 51), top: "away 2026-12-13 17:51" },
    ];

    for (const { id, since, top } of cases) {
      const state = makeBoardState(() => {}, now);
      const reply = JSON.stringify({ ...board, away_since: since.toISOString() });
      await readBoard(makeExecFromRuns([makeExitZeroRun(reply)]), state);

      const rows = drawStrip(state, 40, paintNothing, cutAscii);

      const counts = "/q 1 · tab 2 · act 26/16 · rev 6/12 !";
      const news = "DEMO-102 Old logs: delete them each nig~";
      assert.deepEqual(rows, [top, counts, news, "15:05 event at 15:05", "15:04 event at 15:04", "15:03 event at 15:03"], id);
    }
  });

  /** After `hub back` the field is null, and a `hub` older than it leaves it out; neither may show away. */
  test("drawStrip omits away row when here", async () => {
    const sample = JSON.parse(SAMPLE);
    const cases = [
      { id: "back", reply: { ...sample, away_since: null } },
      { id: "old hub", reply: sample },
    ];

    for (const { id, reply } of cases) {
      const rows = drawStrip(await readState(JSON.stringify(reply)), 40, paintNothing, cutAscii);

      assert.equal(rows.length, 6, id);
      assert.equal(rows[0], "/q 1 · tab 2 · act 26/16 · rev 6/12 !", id);
    }
  });

  /** Colors must match hub board's, so a count or time reads the same in both. */
  test("drawStrip paints counts and times", async () => {
    const state = await readState();
    const paintTags = (kind, text) => `<${kind}>${text}</>`;

    const [first, , event] = drawStrip(state, 40, paintTags, (text) => text);

    assert.equal(first, "/q <waits>1</> · tab <waits>2</> · act <held>26</>/16 · rev 6/12 <problem>!</>");
    assert.equal(event, "<quiet>15:05</> DEMO-118 Faster search: report");
  });

  /** Row 2 must show the most urgent news first, or a stalled run hides behind a question. */
  test("drawStrip row 2 shows most urgent news", async () => {
    const sample = JSON.parse(SAMPLE);
    const cases = [
      { id: "problem", reply: { ...sample, problems: ["auto run 7 stalled"] }, second: "! auto run 7 stalled" },
      { id: "question", reply: sample, second: "DEMO-102 Old logs: delete them each nig~" },
      { id: "neither", reply: { ...sample, questions: [] }, second: "read 15:06" },
    ];

    for (const { id, reply, second } of cases) {
      const state = await readState(JSON.stringify(reply));

      const rows = drawStrip(state, 40, paintNothing, cutAscii);

      assert.equal(rows[1], second, id);
    }
  });

  /** A failed `card` call empties the list, so the strip must not say nothing waits. */
  test("drawStrip shows why questions went unread", async () => {
    const reply = {
      ...JSON.parse(SAMPLE),
      questions: [],
      problems: ["questions: card: no default vault"],
    };
    const state = await readState(JSON.stringify(reply));

    const [first] = drawStrip(state, 40, paintNothing, cutAscii);

    assert.equal(first, "questions not read: card: no default va~");
  });

  /** After a failed or killed read the user still sees the last counts, how old they are, and why. */
  test("drawStrip shows last counts and read error", async () => {
    const cases = [
      {
        id: "hub failed",
        run: { stdout: "", stderr: "hub: card: timed out\n", code: 1, killed: false },
        second: "board not read since 15:06: card: timed~",
      },
      {
        id: "killed at the timeout",
        run: { stdout: SAMPLE, stderr: "", code: 0, killed: true },
        second: "board not read since 15:06: timed out a~",
      },
    ];

    for (const { id, run, second } of cases) {
      const state = makeBoardState(() => {});
      const exec = makeExecFromRuns([makeExitZeroRun(SAMPLE), run]);

      await readBoard(exec, state);
      await readBoard(exec, state);

      const rows = drawStrip(state, 40, paintNothing, cutAscii);
      const event = "15:05 DEMO-118 Faster search: report";
      assert.deepEqual(rows, ["/q 1 · tab 2 · act 26/16 · rev 6/12 !", second, event, "", "", ""], id);
    }
  });
});

describe("readBoard", () => {
  /** Pi throws from a stale `pi.exec`; a read must fail, not stop every later read. */
  test("readBoard keeps reading after exec throws", async () => {
    const state = makeBoardState(() => {});
    let runs = 0;
    const exec = async () => {
      runs += 1;
      if (runs === 1) throw new Error("extension is no longer active");
      return makeExitZeroRun(SAMPLE);
    };

    const failed = await readBoard(exec, state);
    const read = await readBoard(exec, state);

    assert.equal(failed.kind, "failed");
    assert.equal(read.kind, "read");
  });

  /**
   * A `hub` from before an install lists no waiting sessions. Read as
   * an empty list, its reply would say no session waits, so the read
   * must fail and name the missing field.
   */
  test("readBoard rejects reply without waiting sessions", async () => {
    const { waiting_sessions: _leftOut, ...older } = JSON.parse(SAMPLE);
    const state = makeBoardState(() => {});
    const exec = makeExecFromRuns([makeExitZeroRun(JSON.stringify(older))]);

    const result = await readBoard(exec, state);

    assert.deepEqual(result, { kind: "failed", reason: "bad reply: no field waiting_sessions" });
  });

  /** Two reads at once double the load on card and Herdr, but the asked-for read must still run. */
  test("readBoard runs a queued read afterwards", async () => {
    const state = makeBoardState(() => {});
    let finishFirstRead;
    let runs = 0;
    const exec = () => {
      runs += 1;
      if (runs > 1) return Promise.resolve(makeExitZeroRun(SAMPLE));
      return new Promise((resolve) => {
        finishFirstRead = resolve;
      });
    };

    const first = readBoard(exec, state);
    const second = await readBoard(exec, state);
    assert.equal(second.kind, "queued");
    assert.equal(runs, 1);

    finishFirstRead(makeExitZeroRun(SAMPLE));
    await first;
    assert.equal(runs, 2);
  });
});

describe("listVisibleQuestions", () => {
  /** An answered question must not come back from a read that began before the save. */
  test("listVisibleQuestions hides saves until reread", async () => {
    const clock = { now: 1000 };
    const state = makeBoardState(() => {}, () => clock.now);
    const [question] = JSON.parse(SAMPLE).questions;
    let finishSlowRead;
    const slowRead = new Promise((resolve) => {
      finishSlowRead = resolve;
    });
    const exec = makeExecFromRuns([slowRead, Promise.resolve(makeExitZeroRun(SAMPLE))]);

    const first = readBoard(exec, state);
    clock.now = 2000;
    hideSaved(state, question);
    finishSlowRead(makeExitZeroRun(SAMPLE));
    await first;
    assert.deepEqual(listVisibleQuestions(state), []);

    clock.now = 3000;
    await readBoard(exec, state);
    assert.deepEqual(listVisibleQuestions(state), [question]);
  });
});

describe("describeQuestionCount", () => {
  /** A count of 0 for questions `card` failed to read would tell the user nothing waits. */
  test("says why when questions went unread", async () => {
    const reply = { ...JSON.parse(SAMPLE), questions: [], problems: ["questions: card: no default vault"] };
    const state = await readState(JSON.stringify(reply));

    assert.equal(describeQuestionCount(state), "questions not read: card: no default vault");
  });

  /** The count line must name /qq, where the question list opens now. */
  test("names /qq for the waiting questions", async () => {
    const state = await readState(SAMPLE);

    assert.equal(describeQuestionCount(state), "questions: 1 (/qq)");
  });
});

describe("describeWaitingSessions", () => {
  /** The strip only counts the sessions, so `/qu` must name each one and why it waits, or the user cannot tell which tab to open. */
  test("names each session with why", async () => {
    const state = await readState(SAMPLE);

    assert.deepEqual(describeWaitingSessions(state), ["tabs: 2", "  demo-118-impl blocked", "  docs-fix needs you, hand off"]);
  });
});

describe("showWaitingCount", () => {
  /**
   * The sidebar count must be the length of each read's wait list, the
   * number `hub waiting` prints. A read whose questions or wait list
   * failed must set no count, or the row would hide what waits.
   */
  test("sets count only from whole reads", async () => {
    const sample = JSON.parse(SAMPLE);
    const failed = { ...sample, questions: [], problems: ["questions: card: no default vault"] };
    const noWaits = { ...sample, waiting_count: 0, problems: ["waits: session-waits.json: bad JSON"] };
    const cases = [
      { id: "read", reply: sample, calls: [["hub", ["waiting", "--set-count", String(sample.waiting_count)]]] },
      { id: "questions-failed", reply: failed, calls: [] },
      { id: "waits-failed", reply: noWaits, calls: [] },
    ];

    for (const { id, reply, calls } of cases) {
      const state = await readState(JSON.stringify(reply));
      const seen = [];
      const exec = async (command, args) => {
        seen.push([command, args]);
        return makeExitZeroRun("");
      };

      await showWaitingCount(exec, state);

      assert.deepEqual(seen, calls, id);
    }
  });
});
