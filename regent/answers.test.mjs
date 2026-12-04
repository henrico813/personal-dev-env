import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { findChoiceByKey, formatAnswerMessage, PROMPT_LINE, saveAnswer } from "./answers.ts";

/** The sample's question, DEMO-102 Q1, with choices A and B. */
const SAMPLE = readFileSync(new URL("./testdata/board-sample.json", import.meta.url), "utf8");
const QUESTION = JSON.parse(SAMPLE).questions[0];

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

describe("findChoiceByKey", () => {
  /** A phone user presses a letter or a digit; a wrong match saves the wrong choice. */
  test("findChoiceByKey picks pressed choice", () => {
    const numbered = { ...QUESTION, choices: [{ label: "1", text: "one" }, { label: "2", text: "two" }] };
    const cases = [
      { id: "lower-case letter", question: QUESTION, key: "b", label: "B" },
      { id: "digit picks by place", question: QUESTION, key: "2", label: "B" },
      { id: "digit label", question: numbered, key: "2", label: "2" },
      { id: "no such letter", question: QUESTION, key: "c", label: null },
      { id: "digit past the last choice", question: QUESTION, key: "3", label: null },
    ];

    for (const { id, question, key, label } of cases) {
      assert.equal(findChoiceByKey(question, key)?.label ?? null, label, id);
    }
  });
});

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
});
