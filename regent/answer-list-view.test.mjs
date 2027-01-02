import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { answerFromList, describeAsker, drawEmptyList, drawListNote, countNeededRows, drawQuestionList, makeListView, refreshListView, saveByKind } from "./answer-list-view.ts";
import { hideSaved, hideWait, makeBoardState, readBoard } from "./board.ts";

/** The sample reply of `hub board --json`, whose questions are DEMO-102 Q1, DEMO-31 Q3 and session pr-143-review's `sq:7`. */
const SAMPLE = JSON.parse(readFileSync(new URL("./testdata/board-sample.json", import.meta.url), "utf8"));

/** A third question, which a later read brings. */
const NEW_QUESTION = { ...SAMPLE.questions[0], key: "DEMO-200", title: "Ship on Friday?" };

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
 * Screens whose user picks the first listed question once for each of
 * `rounds`, gives that round's dialog replies, and then closes the list.
 * `lists` holds the card keys or session names and `notes` the note lines of each list
 * shown.
 */
function makeScriptedScreens(rounds) {
  const lists = [];
  const notes = [];
  let round = -1;
  const screens = {
    async pickQuestion(view) {
      lists.push(view.questions.map(describeAsker));
      notes.push(drawListNote(view, 40, paintNothing));
      round += 1;
      return round < rounds.length ? view.questions[0] : null;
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
    view.selected = 1;

    await readSample(state, { questions: [NEW_QUESTION, ...SAMPLE.questions] });
    refreshListView(view, state);

    assert.equal(view.questions[view.selected].key, "DEMO-31");
  });

  /** The list stays open after its last question is answered, so it must then say that none waits, or the user faces a heading with no row and no way to tell why. */
  test("refreshListView says when none waits", async () => {
    const state = await makeSampleState({ questions: [SAMPLE.questions[0]], session_questions: [] });
    const view = makeListView(state);

    hideSaved(state, SAMPLE.questions[0]);
    refreshListView(view, state);

    assert.equal(view.empty, "No questions wait");
  });

  /** A session question has no other screen in regent, so a list without it, or one that shows the empty screen when only session questions wait, leaves the user no way to answer it. */
  test("refreshListView puts session questions last", async () => {
    const withCards = makeListView(await makeSampleState());
    const sessionOnly = makeListView(await makeSampleState({ questions: [] }));

    assert.deepEqual(withCards.questions.map(describeAsker), ["DEMO-102", "DEMO-31", "pr-143-review"]);
    assert.deepEqual(sessionOnly.questions.map(describeAsker), ["pr-143-review"]);
    assert.equal(sessionOnly.empty, null);
  });

  /** A session question stays listed after its save until the next read, and a second `hub answer --wait` on it fails, so a saved one must leave the list at once. */
  test("refreshListView drops a hidden session question", async () => {
    const state = await makeSampleState();
    const view = makeListView(state);

    hideWait(state, "sq:7");
    refreshListView(view, state);

    assert.deepEqual(view.questions.map(describeAsker), ["DEMO-102", "DEMO-31"]);
  });
});

describe("drawEmptyList", () => {
  const cases = [
    { id: "no-question", state: () => makeSampleState({ questions: [], session_questions: [] }), reason: ["No questions wait"] },
    { id: "no-read-yet", state: async () => makeBoardState(() => {}), reason: ["board not read yet; try again soon"] },
    {
      id: "questions-unread",
      state: () => makeSampleState({ questions: [], session_questions: [], problems: ["questions: card: no default vault is set"] }),
      reason: ["questions not read: card: no default", "vault is set"],
    },
  ];
  for (const { id, state, reason } of cases) {
    /** With no question the screen stays open, so it must say why, where the other waits are and how to close it. Pi stops on a line wider than the screen, and the phone's screen has 40 columns. */
    test(`drawEmptyList gives reason, /board, keys (${id})`, async () => {
      const view = makeListView(await state());

      const lines = drawEmptyList(view.empty, 40, paintNothing);

      assert.deepEqual(lines, [...reason, "/board lists the other waits", "? help  Esc close"]);
    });
  }
});

describe("answerFromList", () => {
  /** Esc in the choice list and No at the confirm must show the list again and save nothing, or the user types /q again for each question, or an answer they turned down reaches the card. */
  test("answerFromList lists again after cancel", async () => {
    const state = await makeSampleState();
    const { lists, screens } = makeScriptedScreens([{ select: undefined }, { select: CHOICE_A, confirm: false }]);
    const saved = [];

    await answerFromList(state, screens, async (question) => saved.push(question.key));

    const allQuestions = ["DEMO-102", "DEMO-31", "pr-143-review"];
    assert.deepEqual(lists, [allQuestions, allQuestions, allQuestions]);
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

    await answerFromList(state, screens, save);

    assert.deepEqual(lists, [["DEMO-102", "DEMO-31", "pr-143-review"], ["DEMO-31", "pr-143-review"]]);
  });

  /** After a failed save the list shows again with the question still in it, so without the whole reason on screen the user takes the answer for saved. */
  test("answerFromList explains a failed save", async () => {
    const state = await makeSampleState();
    const { notes, screens } = makeScriptedScreens([{ select: CHOICE_A, confirm: true }]);

    // The reason is the line `hub answer` prints for a question answered elsewhere.
    await answerFromList(state, screens, async () => ({ kind: "kept", reason: "DEMO-102 has no open question Q1" }));

    assert.deepEqual(notes[1], ["not saved: DEMO-102 has no open question", "Q1"]);
  });

  /** A save can reach the card and still need the user, such as when the hub agent was not told, and the list is then the only place that says so. */
  test("answerFromList shows a save's warning", async () => {
    const state = await makeSampleState();
    const { notes, screens } = makeScriptedScreens([{ select: CHOICE_A, confirm: true }]);
    const note = "saved, but DEMO-102 still shows it open; tell the hub";

    await answerFromList(state, screens, async () => ({ kind: "saved-with-note", note }));

    assert.deepEqual(notes[1], ["saved, but DEMO-102 still shows it open;", "tell the hub"]);
  });
});

describe("saveByKind", () => {
  /** A card question saved with `hub answer --wait`, or a session question with `hub answer KEY Qn`, fails and saves nothing. */
  test("saveByKind routes each question kind", async () => {
    const view = makeListView(await makeSampleState());
    const calls = [];
    const save = saveByKind({
      card: async (question) => (calls.push(["card", question.key]), { kind: "saved" }),
      session: async (question) => (calls.push(["session", question.id]), { kind: "saved" }),
    });

    for (const question of view.questions) await save(question, { kind: "typed", text: "yes" });

    assert.deepEqual(calls, [["card", "DEMO-102"], ["card", "DEMO-31"], ["session", "sq:7"]]);
  });
});

describe("drawQuestionList", () => {
  test("refreshListView keeps only matching questions", async () => {
    const state = await makeSampleState();
    const view = makeListView(state);
    view.search.query = "log folder";

    refreshListView(view, state);

    assert.deepEqual(view.questions.map((question) => question.key), ["DEMO-102"]);
  });

  test("heading counts matches of all questions", async () => {
    const state = await makeSampleState();
    const view = makeListView(state);
    view.search.query = "log folder";
    refreshListView(view, state);

    assert.equal(drawQuestionList(view, 40, 8, paintNothing)[0], "Questions 1 of 3");
  });

  test("shows picked text within 40 columns", async () => {
    const view = makeListView(await makeSampleState());

    const rows = drawQuestionList(view, 40, 16, paintNothing);

    assert.ok(rows.some((row) => row.startsWith("The log folder grew to 40 GB")));
    assert.ok(rows.every((row) => row.length <= 40));
  });

  test("drawQuestionList wraps picked text at 100 columns", async () => {
    const question = { ...SAMPLE.questions[0], text: ["word ".repeat(60).trim()] };
    const view = makeListView(await makeSampleState({ questions: [question] }));

    const rows = drawQuestionList(view, 200, 16, paintNothing);

    assert.ok(rows.some((row) => row.length > 90));
    assert.ok(rows.every((row) => row.length <= 100));
  });

  test("cuts long text, keeping the keys row", async () => {
    const view = makeListView(await makeSampleState());

    const rows = drawQuestionList(view, 40, 7, paintNothing);

    assert.equal(rows.length, 7);
    assert.match(rows.at(-2), /^↓ \d+ more$/);
    assert.match(rows.at(-1), /Enter open/);
  });

  test("needed rows show five of seven questions", async () => {
    const questions = [1, 2, 3, 4, 5, 6, 7].map((n) => ({ ...SAMPLE.questions[0], key: `DEMO-${n}`, card_number: n }));
    const view = makeListView(await makeSampleState({ questions }));

    const rows = drawQuestionList(view, 40, countNeededRows(view), paintNothing);

    assert.equal(rows.filter((row) => /^[> ] DEMO-\d/.test(row)).length, 5);
    assert.ok(rows.includes("The log folder grew to 40 GB last week,"));
  });

  test("countNeededRows adds a row for search", async () => {
    const questions = [1, 2, 3, 4, 5, 6, 7].map((n) => ({ ...SAMPLE.questions[0], key: `DEMO-${n}`, card_number: n }));
    const view = makeListView(await makeSampleState({ questions }));

    assert.equal(countNeededRows(view), 11);
    view.search.query = "log";
    assert.equal(countNeededRows(view), 12);
  });
});
