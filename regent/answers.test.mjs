import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { actOnWait, drawWait, findChoiceByKey, formatAnswerMessage, listWaitScreens, PROMPT_LINE, saveAnswer, saveSessionAnswer } from "./answers.ts";

/** The sample's question, DEMO-102 Q1, with choices A and B. */
const SAMPLE = readFileSync(new URL("./testdata/board-sample.json", import.meta.url), "utf8");
const QUESTION = JSON.parse(SAMPLE).questions[0];

/** The sample reply, whose nine waits hold every kind `/q` draws. */
const BOARD = JSON.parse(SAMPLE);

/** Returns the sample wait with `id`, such as the flag wait `flag:docs-fix`. */
const findWait = (id) => BOARD.waits.find((wait) => wait.id === id);

/** A flag wait whose session is gone, as the hub lists it. */
const GONE_FLAG = { ...findWait("flag:docs-fix"), answer_with: "hub unflag docs-fix --why" };

/** A waiting proposal for the draft DEMO-KB-005, as the hub lists it. */
const PROPOSAL_WAIT = {
  id: "proposal:0a1b",
  kind: "proposal",
  number: null,
  text: "DEMO-KB-005 Retry uploads",
  card: "DEMO-KB-005",
  session: null,
  asked_at: null,
  answer_with: "/qg",
};

/** Noon on 2026-12-14 in the PC's zone, the day the sample's waits were asked. */
const NOON = new Date(2026, 11, 14, 12, 0);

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

describe("drawWait", () => {
  /** Returns the `/q` screen of `wait` alone, as `listWaitScreens` makes it from the sample. */
  const makeScreen = (wait) => listWaitScreens({ ...BOARD, waits: [wait] }, () => false)[0];

  /** A session wait had no screen with its text before; this is a flag wait's screen at 40 columns. */
  test("drawWait shows session wait and keys", () => {
    const wait = { ...findWait("flag:docs-fix"), asked_at: new Date(2026, 11, 14, 10, 2).toISOString() };

    const rows = drawWait(makeScreen(wait), { index: 4, total: 9 }, 40, NOON);

    assert.deepEqual(rows, ["5 of 9 · tab · asked 10:02", "docs-fix", "needs the API key", "", "g go to tab   x end wait   h l"]);
  });

  /** A time alone would read as today, so a wait asked on an earlier day must show its date. */
  test("drawWait shows date of earlier day", () => {
    const wait = { ...findWait("flag:docs-fix"), asked_at: new Date(2026, 11, 13, 10, 2).toISOString() };

    const rows = drawWait(makeScreen(wait), { index: 0, total: 1 }, 40, NOON);

    assert.equal(rows[0], "1 of 1 · tab · asked 2026-12-13");
  });

  /** `pde-pr-approve` takes the approval's ID, such as `0d4c1c57b6`, not the short ref the wait ID carries. */
  test("drawWait names approval by its ID", () => {
    const rows = drawWait(makeScreen(findWait("apv:A1c57b6")), { index: 0, total: 1 }, 40, NOON);

    assert.ok(rows.includes("pde-pr-approve 0d4c1c57b6"), rows.join("\n"));
  });

  /**
   * `x` on a blocked pane would end nothing, and `g` on a gone session
   * has no tab to show, so the keys row offers only what the wait allows
   * and a gone session says so.
   */
  test("drawWait shows keys and gone session", () => {
    const cases = [
      { id: "flag wait", wait: findWait("flag:docs-fix"), keys: "g go to tab   x end wait   h l" },
      { id: "blocked pane", wait: findWait("blocked:p3:12"), keys: "g go to tab   h l" },
      { id: "gone session", wait: GONE_FLAG, keys: "x end wait   h l", gone: true },
      { id: "review", wait: findWait("review:DEMO-14"), keys: "h l" },
    ];

    for (const { id, wait, keys, gone = false } of cases) {
      const rows = drawWait(makeScreen(wait), { index: 0, total: 1 }, 40, NOON);

      assert.equal(rows.at(-1), keys, id);
      assert.equal(rows.includes("session gone"), gone, id);
    }
  });

  /** `/qg` decides a proposal, so the wait's screen names the key that opens it and no command to type. */
  test("drawWait shows Enter on proposal wait", () => {
    const rows = drawWait(makeScreen(PROPOSAL_WAIT), { index: 0, total: 2 }, 40, NOON);

    assert.deepEqual(rows, ["1 of 2 · proposal", "DEMO-KB-005", "DEMO-KB-005 Retry uploads", "", "Enter opens /qg   h l"]);
  });

  /** Pi stops on a row wider than the screen, and the phone has 40 columns. */
  test("drawWait rows fit 40 columns", () => {
    const longName = "a-session-name-longer-than-the-phone-screen";
    const long = {
      ...findWait("flag:docs-fix"),
      id: `flag:${longName}`,
      session: longName,
      text: "see https://example.com/a/very/long/path/that/never/breaks/at/a/space",
      answer_with: `go ${longName}`,
    };
    const screens = [...listWaitScreens(BOARD, () => false), makeScreen(long)];

    for (const screen of screens.filter((each) => each.kind === "other")) {
      for (const row of drawWait(screen, { index: 9, total: 10 }, 40, NOON)) {
        assert.ok(row.length <= 40, `wider than 40 in ${screen.wait.id}: ${row}`);
      }
    }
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
