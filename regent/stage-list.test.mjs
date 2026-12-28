import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  drawStageDetail,
  drawTodoScreen,
  makeTodoScreen,
  moveStageSelection,
  pressTodoKey,
  readStageCards,
  readTodoCards,
} from "./stage-list.ts";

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

/** A run that exited 0 and printed nothing. */
const QUIET_RUN = { stdout: "", stderr: "", code: 0, killed: false };

/** The model the fake dry run picks. A real name, since the confirm question that holds it passes a phone's 40 columns. */
const MODEL = "claude-code/claude-fable-5-2#high";

/** A ready todo card of the board reply, with `fields` in place of its own. */
const makeRow = (key, fields = {}) => ({
  key,
  project: "Demo",
  title: "Faster search",
  stage: "todo",
  readiness: "ready",
  waiting_on: null,
  next: "start",
  next_detail: null,
  needs_owner: false,
  work_summary: "Search answers in a second",
  ...fields,
});

/** A fake `hub` that records each call, such as `hub board --json --todo`, and refuses one `runs` lacks. */
function makeRecordingExec(runs) {
  const calls = [];
  const exec = async (command, args) => {
    const call = [command, ...args].join(" ");
    calls.push(call);
    return runs[call] ?? makeFailedRun("hub: no such run\n");
  };
  return { calls, exec };
}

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

describe("readTodoCards", () => {
  /** The list must hold every todo card in hub's order from one read, since a board read is slow. */
  test("readTodoCards lists todo rows in reply order", async () => {
    const reply = {
      cards: [
        makeRow("DEMO-10", { stage: "active", readiness: "in_progress" }),
        makeRow("DEMO-12"),
        makeRow("DEMO-11", { readiness: "waiting_on", waiting_on: "DEMO-12" }),
      ],
    };
    const { calls, exec } = makeRecordingExec({ "hub board --json --todo": makeJsonRun(reply) });

    const read = await readTodoCards(exec);

    assert.deepEqual(read, { cards: [reply.cards[1], reply.cards[2]], error: null });
    assert.deepEqual(calls, ["hub board --json --todo"]);
  });

  /** A hub of another version can send rows without a field the screen draws, and a row with no readiness crashes `/qt` when drawn. */
  test("readTodoCards refuses a row missing a field", async () => {
    const reply = { cards: [makeRow("DEMO-12"), makeRow("DEMO-13", { readiness: undefined })] };
    const { exec } = makeRecordingExec({ "hub board --json --todo": makeJsonRun(reply) });

    const read = await readTodoCards(exec);

    assert.deepEqual(read, { cards: [], error: "bad reply: bad field cards" });
  });
});

/** The run folder the screen's starts go to. */
const RUN = "/runs/hub";

/** The dry run of DEMO-12 in `RUN`, as `makeRecordingExec` records the call. */
const PREVIEW_CALL = "hub start --run /runs/hub DEMO-12 --dry-run --json";

/** The start of DEMO-12 in `RUN` on `MODEL`. */
const START_CALL = `hub start --run /runs/hub DEMO-12 --model ${MODEL}`;

/** Hub's answers for a board of two todo cards, a dry run of DEMO-12 and its start. */
const TODO_RUNS = {
  "hub board --json --todo": makeJsonRun({ cards: [makeRow("DEMO-11"), makeRow("DEMO-12")] }),
  [PREVIEW_CALL]: makeJsonRun({ handoff: "/handoffs/demo-12-worker.md", model: MODEL }),
  [START_CALL]: QUIET_RUN,
};

/** A `/qt` screen on DEMO-11, with DEMO-12 below it, whose starts go to `RUN`. */
const makeTwoCardScreen = () => makeTodoScreen([makeRow("DEMO-11"), makeRow("DEMO-12")], RUN);

/** A confirm line for DEMO-12 in Demo on `model`. */
const makeConfirm = (model) => ({ kind: "confirm", key: "DEMO-12", project: "Demo", model, run: RUN, shownAt: 0 });

/**
 * Presses each of `keys` in turn on `screen`, waiting for each to finish.
 * A fake clock puts two seconds between keys, so Enter on a confirm line counts.
 */
async function pressKeys(screen, keys, exec) {
  let now = 0;
  for (const key of keys) {
    now += 2000;
    await pressTodoKey(screen, key, exec, () => {}, () => now);
  }
}

/** A clock an hour past the one `pressKeys` uses, so Enter on a confirm line counts. */
const readLateClock = () => 3_600_000;

/** Cuts at `width` with `~`, as the screen does, for text of plain letters. */
const cutAscii = (text, width) => (text.length <= width ? text : `${text.slice(0, width - 1)}~`);

describe("pressTodoKey", () => {
  /** The user confirms the card, project and model the question names, so a start of any other card, model or run, or a question with the wrong project, puts a worker on work the user did not pick. */
  test("pressTodoKey starts only the confirmed card", async () => {
    const { calls, exec } = makeRecordingExec(TODO_RUNS);
    const screen = makeTwoCardScreen();

    await pressKeys(screen, ["j", "s"], exec);
    const question = drawTodoScreen(screen, 40, cutAscii);
    await pressTodoKey(screen, "enter", exec, () => {}, readLateClock);

    const startCalls = calls.filter((call) => call.startsWith("hub start"));
    // The card's project is Demo and its title Faster search, so a question built from the title fails here.
    assert.deepEqual(question, ["Start DEMO-12 in Demo on", "claude-code/claude-fable-5-2#high?", "Enter / Esc"]);
    assert.deepEqual(startCalls, [PREVIEW_CALL, START_CALL]);
  });

  /** The second key is the guard against a stray tap, so no other key may start a worker. */
  test("pressTodoKey starts nothing without Enter", async () => {
    const { calls, exec } = makeRecordingExec(TODO_RUNS);
    const screen = makeTwoCardScreen();

    await pressKeys(screen, ["j", "s", "j", "s", "q", " "], exec);

    assert.deepEqual(calls, [PREVIEW_CALL]);
    assert.equal(screen.view.kind, "confirm");
  });

  /** The confirm line opens up to a minute after `s`, so the second counts from when it shows, or an Enter typed ahead would start a worker the user never confirmed. */
  test("pressTodoKey waits before Enter counts", async () => {
    const { calls, exec: recordCall } = makeRecordingExec(TODO_RUNS);
    let now = 0;
    const readClock = () => now;
    // s is pressed at 0, and the dry run answers five seconds later.
    const exec = async (command, args) => {
      const run = await recordCall(command, args);
      if (args.includes("--dry-run")) now = 5000;
      return run;
    };
    const screen = makeTwoCardScreen();
    await pressTodoKey(screen, "j", exec, () => {}, readClock);
    await pressTodoKey(screen, "s", exec, () => {}, readClock);

    // The confirm line showed at 5000, so 5999 is a millisecond too early.
    now = 5999;
    await pressTodoKey(screen, "enter", exec, () => {}, readClock);
    const earlyCalls = [...calls];
    const earlyView = screen.view.kind;
    now = 6000;
    await pressTodoKey(screen, "enter", exec, () => {}, readClock);

    assert.deepEqual(earlyCalls, [PREVIEW_CALL]);
    assert.equal(earlyView, "confirm");
    assert.equal(calls[1], START_CALL);
  });

  /** A start takes up to three minutes, and a second Enter in that time would put a second worker on the card. */
  test("pressTodoKey ignores Enter during a start", async () => {
    let finishStart = () => {};
    const held = new Promise((resolve) => (finishStart = resolve));
    const calls = [];
    // The start call does not answer until `finishStart` runs.
    const exec = async (command, args) => {
      const call = [command, ...args].join(" ");
      calls.push(call);
      if (call === START_CALL) await held;
      return TODO_RUNS[call];
    };
    const screen = makeTwoCardScreen();
    await pressKeys(screen, ["j", "s"], exec);

    // The second Enter arrives while the first Enter's start is still running.
    const firstEnter = pressTodoKey(screen, "enter", exec, () => {}, readLateClock);
    const secondEnter = pressTodoKey(screen, "enter", exec, () => {}, readLateClock);
    finishStart();
    await Promise.all([firstEnter, secondEnter]);

    const startCalls = calls.filter((call) => call.includes("--model"));
    assert.deepEqual(startCalls, [START_CALL]);
  });

  /** Without a run folder hub picks a run itself, which can be an auto run, so `s` must ask hub nothing and say why. */
  test("pressTodoKey refuses a start without a run", async () => {
    const { calls, exec } = makeRecordingExec(TODO_RUNS);
    const screen = makeTodoScreen([makeRow("DEMO-12")], null);

    await pressKeys(screen, ["s"], exec);

    assert.deepEqual(calls, []);
    assert.equal(screen.note, "no run folder; set HUB_RUN or run hub next --run DIR");
  });

  /** Esc must leave the confirm line for good, so a later Enter opens details and starts nothing. */
  test("pressTodoKey cancels on Esc", async () => {
    const { calls, exec } = makeRecordingExec(TODO_RUNS);
    const screen = makeTwoCardScreen();

    await pressKeys(screen, ["j", "s", "escape", "enter"], exec);

    assert.deepEqual(calls, [PREVIEW_CALL]);
    assert.equal(screen.view.kind, "detail");
  });

  /** The model read takes up to a minute, and a confirm line that opens after Esc would catch the next Enter. */
  test("pressTodoKey drops a reply after Esc", async () => {
    let finishDryRun = () => {};
    const exec = () => new Promise((resolve) => (finishDryRun = resolve));
    const screen = makeTwoCardScreen();

    // The dry run is still running when Esc arrives, and answers afterwards.
    const reading = pressTodoKey(screen, "s", exec, () => {});
    await pressTodoKey(screen, "escape", exec, () => {});
    finishDryRun(makeJsonRun({ model: MODEL }));
    await reading;

    assert.deepEqual(screen.view, { kind: "list" });
  });

  /** A card hub refuses must show hub's reason and no confirm line, or the user confirms a start that fails. */
  test("pressTodoKey shows a refused preview's line", async () => {
    const refusal = makeFailedRun("hub: DEMO-12 no criteria: add a checkbox under Acceptance Criteria\n");
    const { calls, exec } = makeRecordingExec({ [PREVIEW_CALL]: refusal });
    const screen = makeTwoCardScreen();

    await pressKeys(screen, ["j", "s"], exec);

    assert.deepEqual(screen.view, { kind: "list" });
    assert.equal(screen.note, "DEMO-12 no criteria: add a checkbox under Acceptance Criteria");
    assert.deepEqual(calls, [PREVIEW_CALL]);
  });

  /** Hub checks again at the start, and a card that left todo meanwhile must show hub's reason, or the user waits for a worker that never came. */
  test("pressTodoKey shows a refused start's line", async () => {
    const refusal = makeFailedRun("hub: DEMO-12 not todo (active): only a todo card starts\n");
    const { exec } = makeRecordingExec({ ...TODO_RUNS, [START_CALL]: refusal });
    const screen = makeTwoCardScreen();

    await pressKeys(screen, ["j", "s", "enter"], exec);

    assert.equal(screen.note, "DEMO-12 not todo (active): only a todo card starts");
  });

  /**
   * A started card left todo, and a list that still shows it invites a second start.
   * The selection must move onto a card of the shorter list, or the screen says `no todo cards` while one is left.
   */
  test("pressTodoKey lists the new read after a start", async () => {
    const afterStart = makeJsonRun({ cards: [makeRow("DEMO-11")] });
    const { exec } = makeRecordingExec({ ...TODO_RUNS, "hub board --json --todo": afterStart });
    const screen = makeTwoCardScreen();

    await pressKeys(screen, ["j", "s", "enter"], exec);

    assert.deepEqual(screen.cards, [makeRow("DEMO-11")]);
    assert.equal(screen.selected, 0);
  });
});

describe("drawTodoScreen", () => {
  /** Pi stops on a line wider than the screen, and the phone's screen is 40 columns. */
  test("drawTodoScreen fits 40 columns in every view", () => {
    const longCard = makeRow("DEMO-12", {
      title: "Faster search and a very long title that runs on",
      readiness: "blocked_external",
      work_summary: "Search answers in under a second for a vault of ten thousand notes",
    });
    const views = [
      { kind: "list" },
      { kind: "detail" },
      { kind: "reading", key: "DEMO-12" },
      makeConfirm(MODEL),
      makeConfirm(`a-provider/${"m".repeat(45)}`),
      { kind: "starting", key: "DEMO-12" },
    ];

    for (const view of views) {
      const note = "DEMO-12 waits on DEMO-11, which is still in review by its owner";
      const lines = drawTodoScreen({ ...makeTodoScreen([longCard, makeRow("DEMO-14")], RUN), view, note }, 80, cutAscii);

      const tooWide = lines.filter((line) => line.length > 40);
      assert.deepEqual(tooWide, [], view.kind);
      assert.notEqual(lines.length, 0, view.kind);
    }
  });

  /** A cut confirm line would hide the model, the one thing the user confirms. */
  test("drawTodoScreen wraps the confirm line whole", () => {
    const screen = { ...makeTwoCardScreen(), view: makeConfirm(MODEL) };

    assert.deepEqual(drawTodoScreen(screen, 40, cutAscii), [
      "Start DEMO-12 in Demo on",
      "claude-code/claude-fable-5-2#high?",
      "Enter / Esc",
    ]);
  });

  /** The user picks a card by its readiness, and a word regent does not know must still show. */
  test("drawTodoScreen lists rows with hub's readiness", () => {
    const cards = [
      makeRow("DEMO-11"),
      makeRow("DEMO-12", { readiness: "waiting_on", waiting_on: "DEMO-11" }),
      makeRow("DEMO-13", { readiness: "blocked_external" }),
    ];

    const lines = drawTodoScreen({ ...makeTodoScreen(cards, RUN), selected: 1 }, 40, cutAscii);

    // The first line is the heading and the last is the key hint.
    assert.deepEqual(lines.slice(1, -1), [
      "  rdy  DEMO-11 Faster search",
      "> wait DEMO-12 Faster search",
      "  blocked_external DEMO-13 Faster search",
    ]);
  });

  /** Enter on a card must show its project and first criterion, what the user reads before a start. */
  test("drawTodoScreen shows a card's project and criterion", () => {
    const card = makeRow("DEMO-12", { readiness: "waiting_on", waiting_on: "DEMO-11" });

    const lines = drawTodoScreen({ ...makeTodoScreen([card], RUN), view: { kind: "detail" } }, 40, cutAscii);

    // The last line is the key hint.
    assert.deepEqual(lines.slice(0, -1), [
      "DEMO-12 Faster search",
      "project: Demo",
      "waits on DEMO-11",
      "Search answers in a second",
    ]);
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
