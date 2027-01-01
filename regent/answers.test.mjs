import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { actOnWait, formatAnswerMessage, listWaitScreens, PROMPT_LINE, saveAnswer, saveSessionAnswer } from "./answers.ts";

/** The sample's question, DEMO-102 Q1, with choices A and B. */
const SAMPLE = readFileSync(new URL("./testdata/board-sample.json", import.meta.url), "utf8");
const QUESTION = JSON.parse(SAMPLE).questions[0];

/** The sample reply, whose nine waits hold every kind `/q` draws. */
const BOARD = JSON.parse(SAMPLE);

/** Returns the sample wait with `id`, such as the flag wait `flag:docs-fix`. */
const findWait = (id) => BOARD.waits.find((wait) => wait.id === id);

/** A flag wait whose session is gone, as the hub lists it. */
const GONE_FLAG = { ...findWait("flag:docs-fix"), answer_with: "hub unflag docs-fix --why" };

/** The answer message's details for choice B of the sample question. */
const DETAILS = {
  key: "DEMO-102",
  title: "Old logs: delete them each night?",
  label: "B",
  text: "delete logs older than 30 days each night",
  note: null,
};

/** A finished `hub answer` run with the given output. */
const makeAnswerRun = (fields) => ({ stdout: "", stderr: "", code: 0, killed: false, ...fields });

describe("saveAnswer", () => {
  /**
   * A second `hub answer` adds a second answer to the card, so each pick
   * runs it once, and only a refusal counts as not saved.
   */
  test("saveAnswer runs once and reports outcome", async () => {
    /** The fields of a run whose echo names `title` and `answer`. */
    const echo = (title, answer = "B") => ({ stdout: `DEMO-102 Q1 answered '${title}': ${answer}\n` });
    const choiceB = { kind: "choice", choice: QUESTION.choices[1] };
    const typed = { kind: "typed", text: "keep it': for now" };
    const cases = [
      { id: "echo names the question", result: makeAnswerRun(echo(QUESTION.title)), kind: "saved" },
      {
        id: "typed answer with a quote and colon",
        pick: typed,
        answer: typed.text,
        result: makeAnswerRun(echo(QUESTION.title, typed.text)),
        kind: "saved",
      },
      { id: "echo names another question", result: makeAnswerRun(echo("Disk size?")), kind: "saved-with-note" },
      {
        id: "partly done",
        result: makeAnswerRun({ code: 1, stderr: "hub: added the answer to DEMO-102 Decisions, but card: timed out\n" }),
        kind: "saved-with-note",
      },
      { id: "timed out", result: makeAnswerRun({ killed: true }), kind: "saved-with-note" },
      { id: "refused", result: makeAnswerRun({ code: 1, stderr: "hub: DEMO-102 has no open question Q1\n" }), kind: "kept" },
    ];

    for (const { id, pick = choiceB, answer = "B", result, kind } of cases) {
      const calls = [];
      const exec = async (command, args) => {
        calls.push([command, ...args]);
        return result;
      };

      const outcome = await saveAnswer(exec, QUESTION, pick);

      assert.equal(outcome.kind, kind, id);
      assert.deepEqual(calls, [["hub", "answer", "--", "DEMO-102", "Q1", answer]], id);
    }
  });
});

describe("formatAnswerMessage", () => {
  /**
   * Pi skips `before_agent_start` for the turn this message starts, so
   * the text alone must name the question and carry the prompt line.
   */
  test("formatAnswerMessage carries question and prompt", () => {
    const text = formatAnswerMessage(DETAILS);

    assert.match(text, /^Card: DEMO-102$/m);
    assert.match(text, /^Question: Old logs: delete them each night\?$/m);
    assert.match(text, /^Answer: B: delete logs older than 30 days each night$/m);
    assert.ok(text.endsWith(PROMPT_LINE));
  });

  /**
   * A timeout or a shifted question may leave the answer off the card,
   * so a message with a note leads with the note's warning and shows the
   * note. Only a message with no note says the answer is saved.
   */
  test("formatAnswerMessage says saved unless noted", () => {
    const cases = [
      { id: "no note", note: null, lead: "The user answered a card question in an answer screen. It is saved on the card." },
      {
        id: "timed out",
        note: "hub answer timed out; check the card",
        lead: "The user answered a card question; read the note before you relay it.",
      },
    ];

    for (const { id, note, lead } of cases) {
      const lines = formatAnswerMessage({ ...DETAILS, note }).split("\n");

      assert.equal(lines[0], lead, id);
      assert.equal(lines.includes(`Note: ${note}`), note !== null, id);
    }
  });

  /** The hub agent relays a session answer to the session, so the text must name it and the wait, not a card. */
  test("formatAnswerMessage names session and wait", () => {
    const details = { key: "pr-143-review", title: "Title ok?", label: "A", text: "keep it", note: null, wait: "sq:7" };

    const text = formatAnswerMessage(details);

    assert.match(text, /^Session: pr-143-review$/m);
    assert.match(text, /^Wait: sq:7$/m);
    assert.doesNotMatch(text, /^Card:/m);
  });
});

describe("saveSessionAnswer", () => {
  /** `hub answer KEY Qn` cannot find a session question, so only `--wait` with the wait ID saves it. */
  test("saveSessionAnswer answers through hub answer --wait", async () => {
    const question = BOARD.session_questions[0];
    const typed = { kind: "typed", text: "-1 day" };
    const calls = [];
    const exec = async (command, args) => {
      calls.push([command, ...args]);
      return makeAnswerRun({});
    };

    const outcome = await saveSessionAnswer(exec, question, typed);

    assert.equal(outcome.kind, "saved");
    assert.deepEqual(calls, [["hub", "answer", "--wait", "sq:7", "--", "-1 day"]]);
  });
});

describe("listWaitScreens", () => {
  /** `/q` must reach every wait `hub waiting` lists; a skipped wait is what the user never sees. */
  test("listWaitScreens keeps every wait and joins questions", () => {
    const screens = listWaitScreens(BOARD, () => false);
    const withoutRows = listWaitScreens({ ...BOARD, questions: [] }, () => false);

    assert.deepEqual(screens.map((screen) => [screen.wait.id, screen.kind]), [
      ["apv:A1c57b6", "other"],
      ["DEMO-102:1", "question"],
      ["DEMO-31:3", "question"],
      ["sq:7", "session_question"],
      ["flag:docs-fix", "other"],
      ["blocked:p3:12", "other"],
      ["card:DEMO-7", "other"],
      ["review:DEMO-14", "other"],
      ["review:DEMO-15", "other"],
    ]);
    assert.equal(withoutRows.find((screen) => screen.wait.id === "DEMO-102:1")?.kind, "other");
  });
});

describe("actOnWait", () => {
  /** A key must run the hub command it stands for, and a key the wait does not offer must run nothing. */
  test("actOnWait runs only keys the wait offers", async () => {
    const cases = [
      { id: "g on a flag wait", wait: findWait("flag:docs-fix"), key: "g", calls: [["hub", "go", "docs-fix"]] },
      {
        id: "x on a flag wait",
        wait: findWait("flag:docs-fix"),
        key: "x",
        calls: [["hub", "unflag", "docs-fix", "--why", "ended by the user"]],
      },
      { id: "x on a blocked pane", wait: findWait("blocked:p3:12"), key: "x", calls: [] },
      { id: "g on a gone session", wait: GONE_FLAG, key: "g", calls: [] },
    ];

    for (const { id, wait, key, calls } of cases) {
      const made = [];
      const exec = async (command, args) => {
        made.push([command, ...args]);
        return makeAnswerRun({ stdout: "done\n" });
      };

      const result = await actOnWait(wait, key, exec);

      assert.deepEqual(made, calls, id);
      assert.equal(result.ok, calls.length > 0, id);
    }
  });
});
