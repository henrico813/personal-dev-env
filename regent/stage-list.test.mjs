import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { makeBoardState, readBoard } from "./board.ts";
import {
  describeListWarning,
  drawStageDetail,
  drawTodoScreen,
  listStageCards,
  makeTodoScreen,
  moveStageSelection,
  pressTodoKey,
  readTodoCards,
} from "./stage-list.ts";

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

/** A run that printed `value` as JSON and exited 0. */
const makeJsonRun = (value) => ({ stdout: JSON.stringify(value), stderr: "", code: 0, killed: false });

/** A run that failed with `stderr` and exit 1. */
const makeFailedRun = (stderr) => ({ stdout: "", stderr, code: 1, killed: false });

/** A run that exited 0 and printed nothing. */
const QUIET_RUN = { stdout: "", stderr: "", code: 0, killed: false };

/** The model the fake dry run picks. A real name, since the confirm question that holds it passes a phone's 40 columns. */
const MODEL = "claude-code/claude-fable-5-2#high";

/** A run of `hub board --json --todo` that printed the sample reply with `cards` and `problems` in place of its own. */
function makeBoardRun(cards, problems = []) {
  const sample = JSON.parse(readFileSync(new URL("./testdata/board-sample.json", import.meta.url), "utf8"));
  return makeJsonRun({ ...sample, cards, problems });
}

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

describe("readTodoCards", () => {
  /** The list must hold every todo card in hub's order from one read, since a board read is slow. */
  test("readTodoCards lists todo rows in reply order", async () => {
    const cards = [
      makeRow("DEMO-10", { stage: "active", readiness: "in_progress" }),
      makeRow("DEMO-12"),
      makeRow("DEMO-11", { readiness: "waiting_on", waiting_on: "DEMO-12" }),
    ];
    const { calls, exec } = makeRecordingExec({ "hub board --json --todo": makeBoardRun(cards) });

    const read = await readTodoCards(exec);

    assert.deepEqual(read, { cards: [cards[1], cards[2]], error: null });
    assert.deepEqual(calls, ["hub board --json --todo"]);
  });

  /** A hub of another version can send rows without a field the screen draws, and a row with no readiness crashes `/qt` when drawn. */
  test("readTodoCards drops a row missing a field", async () => {
    const cards = [makeRow("DEMO-12"), makeRow("DEMO-13", { readiness: undefined })];
    const { exec } = makeRecordingExec({ "hub board --json --todo": makeBoardRun(cards) });

    const read = await readTodoCards(exec);

    assert.deepEqual(read, { cards: [cards[0]], error: null });
  });

  /** Hub exits 0 with no cards when `card list` fails, and `/qt` must not then tell the user that no card waits. */
  test("readTodoCards reports hub's cards problem", async () => {
    const reply = makeBoardRun([], ["cards: no default vault"]);
    const { exec } = makeRecordingExec({ "hub board --json --todo": reply });

    const read = await readTodoCards(exec);

    assert.deepEqual(read, { cards: [], error: "no default vault" });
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
  "hub board --json --todo": makeBoardRun([makeRow("DEMO-11"), makeRow("DEMO-12")]),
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

  /**
   * A start takes up to three minutes. A second Enter in that time would put a second worker on the card,
   * and Esc would close the screen before the start's line shows.
   */
  test("pressTodoKey ignores keys during a start", async () => {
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

    // A second Enter and an Esc arrive while the first Enter's start is still running.
    const firstEnter = pressTodoKey(screen, "enter", exec, () => {}, readLateClock);
    const secondEnter = pressTodoKey(screen, "enter", exec, () => {}, readLateClock);
    const escape = pressTodoKey(screen, "escape", exec, () => {}, readLateClock);
    finishStart();
    const [, , escapeOutcome] = await Promise.all([firstEnter, secondEnter, escape]);

    const startCalls = calls.filter((call) => call.includes("--model"));
    assert.deepEqual(startCalls, [START_CALL]);
    assert.equal(escapeOutcome, "stay");
  });

  /** Esc pressed alone while a start runs must keep `/qt` open, or the start's line, which says whether a worker came, never shows. */
  test("pressTodoKey keeps the screen on Esc while starting", async () => {
    let finishStart = () => {};
    const held = new Promise((resolve) => (finishStart = resolve));
    // The start call does not answer until `finishStart` runs.
    const exec = async (command, args) => {
      const call = [command, ...args].join(" ");
      if (call === START_CALL) await held;
      return TODO_RUNS[call];
    };
    const screen = makeTwoCardScreen();
    await pressKeys(screen, ["j", "s"], exec);

    // Esc is the only key that arrives while the start runs.
    const enter = pressTodoKey(screen, "enter", exec, () => {}, readLateClock);
    const escapeOutcome = await pressTodoKey(screen, "escape", exec, () => {}, readLateClock);
    finishStart();
    await enter;

    assert.equal(escapeOutcome, "stay");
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

  /** After `s`, Esc, `j` and `s`, the first card's late model must not open its confirm line, or Enter starts a card the user moved away from. */
  test("pressTodoKey drops the first card's late reply", async () => {
    const answers = [];
    // Each dry run waits until the test answers it.
    const exec = () => new Promise((resolve) => answers.push(resolve));
    const screen = makeTwoCardScreen();

    // s reads DEMO-11's model, then Esc, j and s read DEMO-12's, so both reads run at once.
    const firstRead = pressTodoKey(screen, "s", exec, () => {});
    await pressTodoKey(screen, "escape", exec, () => {});
    await pressTodoKey(screen, "j", exec, () => {});
    const secondRead = pressTodoKey(screen, "s", exec, () => {});
    answers[0](makeJsonRun({ model: "model-for-demo-11" }));
    await firstRead;
    const viewAfterLateReply = screen.view;
    answers[1](makeJsonRun({ model: MODEL }));
    await secondRead;

    assert.deepEqual(viewAfterLateReply, { kind: "reading", key: "DEMO-12" });
  });

  /** A card hub refuses must show hub's reason and no confirm line, or the user confirms a start that fails. */
  test("pressTodoKey shows refusal instead of confirm", async () => {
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
  test("pressTodoKey rereads and reselects after a start", async () => {
    const afterStart = makeBoardRun([makeRow("DEMO-11")]);
    const { exec } = makeRecordingExec({ ...TODO_RUNS, "hub board --json --todo": afterStart });
    const screen = makeTwoCardScreen();

    await pressKeys(screen, ["j", "s", "enter"], exec);

    assert.deepEqual(screen.cards, [makeRow("DEMO-11")]);
    assert.equal(screen.selected, 0);
  });

  /** A start that failed or timed out may still have moved the card, so the list must be read again or it shows a card that left todo. */
  test("pressTodoKey rereads after failed starts", async () => {
    const cases = [
      { id: "exit-code", run: makeFailedRun("") },
      { id: "timed-out", run: { stdout: "", stderr: "", code: 0, killed: true } },
    ];

    for (const { id, run } of cases) {
      const afterStart = makeBoardRun([makeRow("DEMO-11")]);
      const { exec } = makeRecordingExec({ ...TODO_RUNS, [START_CALL]: run, "hub board --json --todo": afterStart });
      const screen = makeTwoCardScreen();

      await pressKeys(screen, ["j", "s", "enter"], exec);

      assert.deepEqual(screen.cards, [makeRow("DEMO-11")], id);
    }
  });

  /** A dry run whose reply names no model must open no confirm line, or Enter starts the card on a model hub never named. */
  test("pressTodoKey refuses a reply without model", async () => {
    const noModel = makeJsonRun({ handoff: "/handoffs/demo-12-worker.md" });
    const { exec } = makeRecordingExec({ ...TODO_RUNS, [PREVIEW_CALL]: noModel });
    const screen = makeTwoCardScreen();

    await pressKeys(screen, ["j", "s"], exec);

    assert.deepEqual(screen.view, { kind: "list" });
    assert.equal(screen.note, "hub start gave no model");
  });

  /** `?` must close `/qt` and show its help, and the screen shows the help only when the key returns `help`. */
  test("pressTodoKey returns help on ?", async () => {
    const { exec } = makeRecordingExec(TODO_RUNS);

    const outcome = await pressTodoKey(makeTwoCardScreen(), "?", exec, () => {});

    assert.equal(outcome, "help");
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

  /**
   * Enter on a card must show its project and first criterion, what the user reads before a start.
   * Hub sends a null criterion for a card that has none, and drawing it must not crash `/qt`.
   */
  test("drawTodoScreen shows a card's project and criterion", () => {
    const cases = [
      {
        id: "waiting",
        card: makeRow("DEMO-12", { readiness: "waiting_on", waiting_on: "DEMO-11" }),
        detail: ["DEMO-12 Faster search", "project: Demo", "waits on DEMO-11", "Search answers in a second"],
      },
      {
        id: "no-criterion",
        card: makeRow("DEMO-13", { readiness: "needs_criteria", work_summary: null }),
        detail: ["DEMO-13 Faster search", "project: Demo", "needs criteria", "no criterion"],
      },
    ];

    for (const { id, card, detail } of cases) {
      const lines = drawTodoScreen({ ...makeTodoScreen([card], RUN), view: { kind: "detail" } }, 40, cutAscii);

      // The last line is the key hint.
      assert.deepEqual(lines.slice(0, -1), detail, id);
    }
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
