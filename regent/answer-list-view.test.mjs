import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { answerFromList, drawEmptyList, drawListNote, countNeededRows, drawWaitList, makeListView, refreshListView, scrollText } from "./answer-list-view.ts";
import { hideSaved, makeBoardState, readBoard } from "./board.ts";

/** The sample reply of `hub board --json`, whose nine waits start with an approval, then DEMO-102 Q1 and DEMO-31 Q3. */
const SAMPLE = JSON.parse(readFileSync(new URL("./testdata/board-sample.json", import.meta.url), "utf8"));

/** A third question, which a later read brings. */
const NEW_QUESTION = { ...SAMPLE.questions[0], key: "DEMO-200", title: "Ship on Friday?" };

/** The wait row of `question`, as `hub board` lists it beside the question row. */
function makeQuestionWait(question) {
  return { id: `${question.key}:${question.card_number}`, kind: "question", number: 1, text: question.title, card: question.key, session: null, asked_at: null, answer_with: "/q" };
}

/** Finds the sample wait with ID `id`. */
const findWait = (id) => SAMPLE.waits.find((wait) => wait.id === id);

/** The place of DEMO-102 Q1 in the sample's list, after the approval. */
const FIRST_QUESTION = 1;

/** A reply whose only waits are seven card questions, DEMO-1 to DEMO-7. */
const SEVEN_QUESTIONS = (() => {
  const questions = [1, 2, 3, 4, 5, 6, 7].map((n) => ({ ...SAMPLE.questions[0], key: `DEMO-${n}`, card_number: n }));
  return { questions, waits: questions.map(makeQuestionWait) };
})();

/** Choice A of DEMO-102, the first sample question, as the choice list words it. */
const CHOICE_A = "A. keep them; add a bigger disk";

/** Makes regent read the sample reply with `changes` laid over it, as a new board read does. */
async function readSample(state, changes = {}) {
  await readBoard(async () => ({ stdout: JSON.stringify({ ...SAMPLE, ...changes }), stderr: "", code: 0, killed: false }), state);
}

/** A board state after one read of the sample reply with `changes` laid over it. */
async function makeSampleState(changes = {}) {
  const state = makeBoardState(() => {});
  await readSample(state, changes);
  return state;
}

/** Leaves the text as it is, so a test reads the lines without color codes. */
const paintNothing = (_kind, text) => text;

/**
 * Screens whose user picks the first listed card question once for each
 * of `rounds`, gives that round's dialog replies, and then closes the
 * list. A round with `pick` picks that wait ID with that action instead.
 * `lists` holds the card keys of the card questions and `notes` the note
 * lines of each list shown.
 */
function makeScriptedScreens(rounds) {
  const lists = [];
  const notes = [];
  let round = -1;
  const screens = {
    async pickWait(view) {
      lists.push(view.waits.filter((screen) => screen.kind === "question").map((screen) => screen.question.key));
      notes.push(drawListNote(view, 40, paintNothing));
      round += 1;
      if (round >= rounds.length) return null;
      const { pick } = rounds[round];
      if (pick !== undefined) return { screen: view.waits.find((screen) => screen.wait.id === pick.id), action: pick.action };
      return { screen: view.waits.find((screen) => screen.kind === "question"), action: "open" };
    },
    select: async () => rounds[round].select,
    input: async () => undefined,
    confirm: async () => rounds[round].confirm,
  };
  return { lists, notes, screens };
}

describe("refreshListView", () => {
  /** A read can add a question above the picked row while the list is open, and Enter must still open the question the user was on, or the answer goes to another card. */
  test("refreshListView keeps the picked question", async () => {
    const state = await makeSampleState();
    const view = makeListView(state);
    view.selected = 2;

    await readSample(state, { questions: [NEW_QUESTION, ...SAMPLE.questions], waits: [makeQuestionWait(NEW_QUESTION), ...SAMPLE.waits] });
    refreshListView(view, state);

    assert.equal(view.waits[view.selected].wait.id, "DEMO-31:3");
  });

  /** The list stays open after its last wait is answered, so it must then say that none waits, or the user faces a heading with no row and no way to tell why. */
  test("refreshListView says when none waits", async () => {
    const state = await makeSampleState({ questions: [SAMPLE.questions[0]], waits: [findWait("DEMO-102:1")] });
    const view = makeListView(state);

    hideSaved(state, SAMPLE.questions[0]);
    refreshListView(view, state);

    assert.equal(view.empty, "Nothing waits on you");
  });
});

describe("drawEmptyList", () => {
  const cases = [
    { id: "no-wait", state: () => makeSampleState({ questions: [], waits: [] }), reason: ["Nothing waits on you"] },
    { id: "no-read-yet", state: async () => makeBoardState(() => {}), reason: ["board not read yet; try again soon"] },
    {
      id: "questions-unread",
      state: () => makeSampleState({ questions: [], waits: [], problems: ["questions: card: no default vault is set"] }),
      reason: ["questions not read: card: no default", "vault is set"],
    },
  ];
  for (const { id, state, reason } of cases) {
    /** With no wait the screen stays open, so it must say why and how to close it. Pi stops on a line wider than the screen, and the phone's screen has 40 columns. */
    test(`drawEmptyList gives reason and keys (${id})`, async () => {
      const view = makeListView(await state());

      const lines = drawEmptyList(view.empty, 40, paintNothing);

      assert.deepEqual(lines, [...reason, "? help  Esc close"]);
    });
  }
});

describe("answerFromList", () => {
  /** Esc in the choice list and No at the confirm must show the list again and save nothing, or the user types /q again for each question, or an answer they turned down reaches the card. */
  test("answerFromList lists again after cancel", async () => {
    const state = await makeSampleState();
    const { lists, screens } = makeScriptedScreens([{ select: undefined }, { select: CHOICE_A, confirm: false }]);
    const saved = [];

    await answerFromList(state, screens, { saveAndTellHub: async (question) => saved.push(question.key) });

    const bothQuestions = ["DEMO-102", "DEMO-31"];
    assert.deepEqual(lists, [bothQuestions, bothQuestions, bothQuestions]);
    assert.deepEqual(saved, []);
  });

  /** A row left in the list after its answer saved fails at the next save with `has no open question Q1`, so the list after a save must hold only what still waits. */
  test("answerFromList drops an answered question", async () => {
    const state = await makeSampleState();
    const { lists, screens } = makeScriptedScreens([{ select: CHOICE_A, confirm: true }]);
    // The real save hides the question the same way, before the next board read.
    const save = async (question) => {
      hideSaved(state, question);
      return { kind: "saved" };
    };

    await answerFromList(state, screens, { saveAndTellHub: save });

    assert.deepEqual(lists, [["DEMO-102", "DEMO-31"], ["DEMO-31"]]);
  });

  /** After a failed save the list shows again with the question still in it, so without the whole reason on screen the user takes the answer for saved. */
  test("answerFromList explains a failed save", async () => {
    const state = await makeSampleState();
    const { notes, screens } = makeScriptedScreens([{ select: CHOICE_A, confirm: true }]);

    // The reason is the line `hub answer` prints for a question answered elsewhere.
    await answerFromList(state, screens, { saveAndTellHub: async () => ({ kind: "kept", reason: "DEMO-102 has no open question Q1" }) });

    assert.deepEqual(notes[1], ["not saved: DEMO-102 has no open question", "Q1"]);
  });

  /** A save can reach the card and still need the user, such as when the hub agent was not told, and the list is then the only place that says so. */
  test("answerFromList shows a save's warning", async () => {
    const state = await makeSampleState();
    const { notes, screens } = makeScriptedScreens([{ select: CHOICE_A, confirm: true }]);
    const note = "saved, but DEMO-102 still shows it open; tell the hub";

    await answerFromList(state, screens, { saveAndTellHub: async () => ({ kind: "saved-with-note", note }) });

    assert.deepEqual(notes[1], ["saved, but DEMO-102 still shows it open;", "tell the hub"]);
  });

  /** Enter on a tab must run hub go for that session, or the user cannot reach a blocked session from /q. */
  test("answerFromList goes to tab on Enter", async () => {
    const state = await makeSampleState();
    const { screens } = makeScriptedScreens([{ pick: { id: "flag:docs-fix", action: "open" } }]);
    const runs = [];
    const runWaitKey = async (wait, key) => {
      runs.push([wait.id, key]);
      return { ok: true, line: "", reread: false };
    };

    await answerFromList(state, screens, { runWaitKey });

    assert.deepEqual(runs, [["flag:docs-fix", "g"]]);
  });

  /** The wait log keeps an ended wait for good, so x must end it only after Yes. */
  test("answerFromList ends flag wait after Yes", async () => {
    const state = await makeSampleState();
    const endDocsFix = { pick: { id: "flag:docs-fix", action: "end" } };
    const { screens } = makeScriptedScreens([{ ...endDocsFix, confirm: false }, { ...endDocsFix, confirm: true }]);
    const runs = [];
    const runWaitKey = async (wait, key) => {
      runs.push([wait.id, key]);
      return { ok: true, line: "", reread: true };
    };

    await answerFromList(state, screens, { runWaitKey });

    assert.deepEqual(runs, [["flag:docs-fix", "x"]]);
  });

  /** A session question saved as a card question would reach no one, so it must go through the session save with its wait ID. */
  test("answerFromList saves a session question by its ID", async () => {
    const state = await makeSampleState();
    const { screens } = makeScriptedScreens([{ pick: { id: "sq:7", action: "open" }, select: "A. keep it", confirm: true }]);
    const saved = [];
    const actions = {
      saveAndTellHub: async (question) => saved.push(["card", question.key]),
      saveSessionAndTellHub: async (question, pick) => {
        saved.push(["session", question.id, pick.choice?.label]);
        return { kind: "saved" };
      },
    };

    await answerFromList(state, screens, actions);

    assert.deepEqual(saved, [["session", "sq:7", "A"]]);
  });
});

describe("drawWaitList", () => {
  /** /q is the one wait screen, so a wait kind it leaves out is one the user never sees. */
  test("drawWaitList lists every kind of wait", async () => {
    const fault = { id: "fault:watcher", kind: "fault", number: null, text: "the watcher stopped", card: null, session: null, asked_at: null, answer_with: "hub start --watch" };
    const view = makeListView(await makeSampleState({ waits: [...SAMPLE.waits, fault] }));

    const pickedName = (place) => drawWaitList({ ...view, selected: place }, 40, 16, paintNothing).find((row) => row.startsWith("> ")).split(" ")[1];
    const names = view.waits.map((_screen, place) => pickedName(place));

    assert.deepEqual(names, ["approval", "DEMO-102", "DEMO-31", "pr-143-review", "tab", "tab", "card", "review", "review", "fault"]);
  });

  test("refreshListView keeps only matching questions", async () => {
    const state = await makeSampleState();
    const view = makeListView(state);
    view.search.query = "log folder";

    refreshListView(view, state);

    assert.deepEqual(view.waits.map((screen) => screen.wait.id), ["DEMO-102:1"]);
  });

  test("heading counts matches of all waits", async () => {
    const state = await makeSampleState();
    const view = makeListView(state);
    view.search.query = "log folder";
    refreshListView(view, state);

    assert.equal(drawWaitList(view, 40, 8, paintNothing)[0], "Waits 1 of 9");
  });

  test("shows picked text within 40 columns", async () => {
    const view = makeListView(await makeSampleState());
    view.selected = FIRST_QUESTION;

    const rows = drawWaitList(view, 40, 16, paintNothing);

    assert.ok(rows.some((row) => row.startsWith("The log folder grew to 40 GB")));
    assert.ok(rows.every((row) => row.length <= 40));
  });

  test("drawWaitList wraps picked text at 100 columns", async () => {
    const question = { ...SAMPLE.questions[0], text: ["word ".repeat(60).trim()] };
    const view = makeListView(await makeSampleState({ questions: [question] }));
    view.selected = FIRST_QUESTION;

    const rows = drawWaitList(view, 200, 16, paintNothing);

    assert.ok(rows.some((row) => row.length > 90));
    assert.ok(rows.every((row) => row.length <= 100));
  });

  test("cuts long text, keeping the keys row", async () => {
    const view = makeListView(await makeSampleState());
    view.selected = FIRST_QUESTION;

    const rows = drawWaitList(view, 40, 7, paintNothing);

    assert.equal(rows.length, 7);
    assert.match(rows.at(-2), /^↓ \d+ more  J K$/);
    assert.match(rows.at(-1), /Enter answer/);
  });

  /** Pi leaves a stale row above a screen that gets shorter. */
  test("keeps the same height on every wait", async () => {
    const view = makeListView(await makeSampleState());

    const heights = view.waits.map((_screen, place) => drawWaitList({ ...view, selected: place }, 40, 12, paintNothing).length);

    assert.deepEqual(new Set(heights), new Set([12]));
  });

  /** The user answers from this text alone, so the recommendation and what happens with no reply must show. */
  test("shows recommendation and if no reply", async () => {
    const view = makeListView(await makeSampleState());
    view.selected = FIRST_QUESTION;

    const text = drawWaitList(view, 100, 30, paintNothing).join(" ");

    assert.match(text, /Recommended: B, since nobody reads logs that old\./);
    assert.match(text, /If no reply: keep them\./);
  });

  /** A question cut at the screen's end would be answered half read, so J must bring its last rows into view. */
  test("J scrolls cut text to its end", async () => {
    const view = makeListView(await makeSampleState());
    view.selected = FIRST_QUESTION;
    const lastTextRow = "If no reply: keep them.";

    for (let press = 0; press < 20; press += 1) scrollText(view, 1);
    const rows = drawWaitList(view, 40, 10, paintNothing);

    assert.equal(rows.length, 10);
    assert.ok(rows.includes(lastTextRow), rows.join("\n"));
    assert.match(rows.at(-2), /^↑ \d+ above  J K$/);
    assert.ok(rows.includes("-".repeat(40)), "the rule under the list stays");
  });

  /** `pde-pr-approve` takes the approval's ID, such as `0d4c1c57b6`, not the short ref the wait ID carries. */
  test("names an approval by its ID", async () => {
    const view = makeListView(await makeSampleState());

    assert.ok(drawWaitList(view, 40, 16, paintNothing).includes("pde-pr-approve 0d4c1c57b6"));
  });

  /** Enter does nothing on a gone session's wait, so the text must say the session is gone. */
  test("says when a flag wait's session is gone", async () => {
    const gone = { ...findWait("flag:docs-fix"), answer_with: "hub unflag docs-fix --why" };
    const view = makeListView(await makeSampleState({ waits: [gone] }));

    assert.ok(drawWaitList(view, 40, 16, paintNothing).includes("session gone"));
  });

  test("needed rows show five of seven questions", async () => {
    const view = makeListView(await makeSampleState(SEVEN_QUESTIONS));

    const rows = drawWaitList(view, 40, countNeededRows(view), paintNothing);

    assert.equal(rows.filter((row) => /^[> ] DEMO-\d/.test(row)).length, 5);
    assert.ok(rows.includes("The log folder grew to 40 GB last week,"));
  });

  test("countNeededRows adds a row for search", async () => {
    const view = makeListView(await makeSampleState(SEVEN_QUESTIONS));

    assert.equal(countNeededRows(view), 11);
    view.search.query = "log";
    assert.equal(countNeededRows(view), 12);
  });
});
