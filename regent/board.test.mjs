import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { describeStripRow, describeWait, drawStrip, hideSaved, hideWait, makeBoardState, makeVisibleBoard, readBoard, showWaitingCount } from "./board.ts";

/** The sample `hub board --json` reply, with every kind of wait but a fault. */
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
  /** The strip must keep six rows at every width, or the chat below it jumps when the screen turns. */
  test("drawStrip fills six rows per width", async () => {
    const state = await readState();
    const cases = [
      { width: 40, first: "9 wait apv 1 act 3/2 rev 3/12 ! q 2" },
      { width: 80, first: "9 wait /q · apv 1 · act 3/2 · rev 3/12 ! · q 2" },
    ];

    for (const { width, first } of cases) {
      const rows = drawStrip(state, width, paintNothing, cutAscii);
      const wait = "tab docs-fix needs the API key";
      assert.deepEqual(rows, [first, wait, "15:05 DEMO-118 Faster search: report", "", "", ""], `width ${width}`);
    }
  });

  /**
   * With nothing waiting, the wide row must say so in the board's own
   * words, not in a zero counter the user has to decode.
   */
  test("drawStrip says nothing waits when wide", async () => {
    const quiet = { waits: [], waiting_count: 0, pending_approvals: [], in_review: { count: 3, limit: 12, failing: 0 } };
    const state = await readState(JSON.stringify({ ...JSON.parse(SAMPLE), ...quiet }));

    const [first] = drawStrip(state, 80, paintNothing, (text) => text);

    assert.equal(first, "nothing waits on you · active 3/2 (1 working) · in review 3/12 · 2 ready");
  });

  /**
   * `/q` stops listing a question once its answer is saved, before the
   * next read. The strip's wait count must drop with it, or the strip
   * counts a question the user cannot find in `/q`.
   */
  test("drawStrip leaves out answered questions", async () => {
    const state = await readState();
    const [question] = JSON.parse(SAMPLE).questions;

    hideSaved(state, question);
    const [first] = drawStrip(state, 40, paintNothing, cutAscii);

    assert.match(first, /^8 wait /);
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

      const counts = "9 wait apv 1 act 3/2 rev 3/12 ! q 2";
      const news = "tab docs-fix needs the API key";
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
      assert.equal(rows[0], "9 wait apv 1 act 3/2 rev 3/12 ! q 2", id);
    }
  });

  /** Colors must match hub board's, so a count or time reads the same in both. */
  test("drawStrip paints counts and times", async () => {
    const state = await readState();
    const paintTags = (kind, text) => `<${kind}>${text}</>`;

    const [first, , event] = drawStrip(state, 40, paintTags, (text) => text);

    assert.equal(first, "<waits>9</> wait apv 1 act <held>3</>/2 rev 3/12 <problem>!</> q 2");
    assert.equal(event, "<quiet>15:05</> DEMO-118 Faster search: report");
  });

  /**
   * Row 2 must show the most urgent news first, or a stalled run hides
   * behind a wait. Of the waits it shows the one asked last, or a new
   * wait hides behind an old one.
   */
  test("drawStrip row 2 shows most urgent news", async () => {
    const sample = JSON.parse(SAMPLE);
    const untimed = sample.waits.map((wait) => ({ ...wait, asked_at: null }));
    const askSessionQuestionLast = (wait) => (wait.id === "sq:7" ? { ...wait, asked_at: "2026-12-14T19:00:00Z" } : wait);
    const cases = [
      { id: "problem", reply: { ...sample, problems: ["auto run 7 stalled"] }, second: "! auto run 7 stalled" },
      { id: "newest of the timed waits", reply: { ...sample, waits: sample.waits.map(askSessionQuestionLast) }, second: "Q3 pr-143-review Title ok?" },
      { id: "no wait has a time", reply: { ...sample, waits: untimed }, second: "apv A1c57b6 demo #358 merge (3h12m left)" },
      { id: "no wait", reply: { ...sample, waits: [], waiting_count: 0 }, second: "read 15:06" },
    ];

    for (const { id, reply, second } of cases) {
      const state = await readState(JSON.stringify(reply));

      const rows = drawStrip(state, 40, paintNothing, cutAscii);

      assert.equal(rows[1], second, id);
    }
  });

  /** A failed `card` or wait-list read empties the list, so the strip must say why and not count 0 waits. */
  test("drawStrip shows why waits went unread", async () => {
    const sample = { ...JSON.parse(SAMPLE), questions: [], waits: [], waiting_count: 0 };
    const cases = [
      { problem: "questions: card: no default vault", first: "questions not read: card: no default va~" },
      { problem: "waits: no run folder", first: "waits not read: no run folder apv 1 act~" },
    ];

    for (const { problem, first } of cases) {
      const state = await readState(JSON.stringify({ ...sample, problems: [problem] }));

      const [row] = drawStrip(state, 40, paintNothing, cutAscii);

      assert.equal(row, first, problem);
    }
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
      assert.deepEqual(rows, ["9 wait apv 1 act 3/2 rev 3/12 ! q 2", second, event, "", "", ""], id);
    }
  });
});

describe("describeStripRow", () => {
  /** The sample's board with `changes` laid over it, as `describeStripRow` takes it. */
  async function readBoardWith(changes) {
    const state = await readState(JSON.stringify({ ...JSON.parse(SAMPLE), ...changes }));
    return state.last;
  }

  /**
   * A cut first row loses the `!` that says a pull request fails and
   * the ready count, so at a phone's 40 columns the row must fit with
   * every part shown, even with three-digit counts.
   */
  test("describeStripRow fits 40 columns", async () => {
    const approvals = (count) => Array.from({ length: count }, (_item, at) => ({ ref: `A${at}`, id: `${at}`, summary: "demo merge", session: null, time_left: null }));
    const twoDigits = {
      waiting_count: 12, pending_approvals: approvals(10), active: { count: 26, limit: 16, working: 2 },
      in_review: { count: 12, limit: 12, failing: 1 }, todo: { count: 150, ready: 118, queued: 0, items: [] },
    };
    const threeDigits = {
      waiting_count: 999, pending_approvals: approvals(999), active: { count: 999, limit: 999, working: 2 },
      in_review: { count: 999, limit: 999, failing: 1 }, todo: { count: 999, ready: 999, queued: 0, items: [] },
    };
    const cases = [
      { id: "two digits", changes: twoDigits, first: "12 wait apv 10 act 26 rev 12 ! q 118" },
      { id: "three digits", changes: threeDigits, first: "999 wait apv 999 act 999 rev 999 ! q 999" },
    ];

    for (const { id, changes, first } of cases) {
      const row = describeStripRow(await readBoardWith(changes), 40, paintNothing);

      assert.equal(row, first, id);
      assert.ok(row.length <= 40, `${id}: ${row.length} columns`);
    }
  });

  /**
   * The row must give up its least needed words first, ` /q`, then the
   * dots, then the limits, so a wider screen shows more and the limit
   * of `act 3/2` stays as long as it can. With no approval waiting the
   * row has no `apv`, which leaves room for the dots at 40 columns, and
   * with no failing pull request it has no `!`.
   */
  test("describeStripRow shortens to fit width", async () => {
    const board = await readBoardWith({});
    const noApproval = await readBoardWith({ pending_approvals: [] });
    const noFailure = await readBoardWith({ in_review: { count: 3, limit: 12, failing: 0 } });
    const cases = [
      { width: 100, row: "9 wait on you (/q) · 1 approval · active 3/2 (1 working) · in review 3/12 (1 PR fails) · 2 ready" },
      { width: 80, row: "9 wait /q · apv 1 · act 3/2 · rev 3/12 ! · q 2" },
      { width: 45, row: "9 wait · apv 1 · act 3/2 · rev 3/12 ! · q 2" },
      { width: 40, row: "9 wait apv 1 act 3/2 rev 3/12 ! q 2" },
      { width: 34, row: "9 wait apv 1 act 3 rev 3 ! q 2" },
    ];

    for (const { width, row } of cases) {
      assert.equal(describeStripRow(board, width, paintNothing), row, `width ${width}`);
    }
    assert.equal(describeStripRow(noApproval, 40, paintNothing), "9 wait /q · act 3/2 · rev 3/12 ! · q 2");
    assert.equal(describeStripRow(noFailure, 45, paintNothing), "9 wait /q · apv 1 · act 3/2 · rev 3/12 · q 2");
  });
});

describe("describeWait", () => {
  /**
   * A fault's text already names what failed, so its row starts with
   * `!` and names no session. A question the hub holds back has no
   * number, and its row must not read `Qnull`.
   */
  test("describeWait draws fault and held question", () => {
    const blank = { id: "", kind: "", number: null, text: "", card: null, session: null, asked_at: null, answer_with: "" };
    const cases = [
      { id: "fault", wait: { ...blank, kind: "fault", text: "auto run 7 stalled", session: "auto-hub" }, row: "! auto run 7 stalled" },
      { id: "held question", wait: { ...blank, kind: "question", text: "Push now?", card: "DEMO-5" }, row: "Q DEMO-5 Push now?" },
    ];

    for (const { id, wait, row } of cases) {
      assert.equal(describeWait(wait), row, id);
    }
  });

  /** A worker's wait also names its card, but the user answers it in the session's tab, so the row names the session. */
  test("describeWait names session before card", () => {
    const wait = { id: "flag:demo-118-impl", kind: "tab", number: null, text: "blocked", card: "DEMO-118", session: "demo-118-impl", asked_at: null, answer_with: "go demo-118-impl" };

    assert.equal(describeWait(wait), "tab demo-118-impl blocked");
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
   * An older `hub` leaves out the wait list or the cards. Read as
   * empty, its reply would say nothing waits, so the read must fail
   * and tell the user to update.
   */
  test("readBoard asks to update an older hub", async () => {
    for (const field of ["waits", "cards"]) {
      const older = JSON.parse(SAMPLE);
      delete older[field];
      const state = makeBoardState(() => {});
      const exec = makeExecFromRuns([makeExitZeroRun(JSON.stringify(older))]);

      const result = await readBoard(exec, state);

      assert.deepEqual(result, { kind: "failed", reason: `update hub: no field ${field}` }, field);
    }
  });

  /**
   * One wait the hub wrote in a shape regent cannot draw must not stop
   * the read. The other waits still show, and a problem line says one
   * was left out.
   */
  test("readBoard leaves out an unreadable wait", async () => {
    const sample = JSON.parse(SAMPLE);
    const reply = { ...sample, waits: [{ id: "sq:9" }, ...sample.waits] };
    const state = makeBoardState(() => {});

    await readBoard(makeExecFromRuns([makeExitZeroRun(JSON.stringify(reply))]), state);

    assert.deepEqual(state.last.waits, sample.waits);
    assert.deepEqual(state.last.problems, ["reply: left out 1 unreadable waits"]);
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

describe("hideSaved", () => {
  /** Returns the IDs of the question waits the list shows. */
  const listQuestionWaits = (state) => makeVisibleBoard(state).waits.filter((wait) => wait.kind === "question").map((wait) => wait.id);

  /** An answered question must not come back from a read that began before the save. */
  test("hideSaved hides the question until reread", async () => {
    const clock = { now: 1000 };
    const state = makeBoardState(() => {}, () => clock.now);
    const [question, other] = JSON.parse(SAMPLE).questions;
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
    assert.deepEqual(listQuestionWaits(state), [`${other.key}:${other.card_number}`]);

    clock.now = 3000;
    await readBoard(exec, state);
    assert.deepEqual(listQuestionWaits(state), [`${question.key}:${question.card_number}`, `${other.key}:${other.card_number}`]);
  });
});

describe("hideWait", () => {
  /** A wait ended in `/q` must leave the strip's count at once, and come back only if a later read still lists it. */
  test("hideWait hides a wait until next read", async () => {
    const clock = { now: 1000 };
    const state = makeBoardState(() => {}, () => clock.now);
    const exec = makeExecFromRuns([makeExitZeroRun(SAMPLE), makeExitZeroRun(SAMPLE)]);
    await readBoard(exec, state);

    clock.now = 2000;
    hideWait(state, "flag:docs-fix");
    const hidden = makeVisibleBoard(state);
    assert.equal(hidden.waiting_count, 8);
    assert.equal(hidden.waits.some((wait) => wait.id === "flag:docs-fix"), false);

    clock.now = 3000;
    await readBoard(exec, state);
    assert.equal(makeVisibleBoard(state).waiting_count, 9);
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
