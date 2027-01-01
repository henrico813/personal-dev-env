import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { answerMoveToTodo, CHANGED_LINE, decideProposal, drawProposal, pickEditor, runEditor, writeEditCopy } from "./proposals.ts";

/** A refinement of DEMO-12 with a long word and a long evidence path, as `hub proposal list --json` gives it. */
const REFINEMENT = {
  id: "0a1b",
  kind: "refinement",
  card: "DEMO-12",
  title: "Retry failed uploads before the run gives up on them",
  context: "Uploads fail on a slow link.\nThe run then stops with nothing saved, see uploadQueueRetryBackoffMilliseconds.",
  acceptance_criteria: ["A failed upload is tried three times before the run reports it", "The report names the file"],
  checks: ["cd app && npm test -- upload"],
  evidence: ["app/src/transport/very/deep/folder/upload-queue-retry.ts:40"],
  text: "---\ntitle: Retry failed uploads\n---\n## Context\nUploads fail on a slow link.\n",
  draft: { context: "Uploads sometimes fail.", acceptance_criteria: "- [ ] Uploads work" },
};

/** A suggested new card, which has no card key and no present draft. */
const NEW_CARD = { ...REFINEMENT, id: "0c2d", kind: "new_card", card: null, draft: null };

/** A run of `hub` that exits 0 with `stdout`. */
const makeRun = (fields) => ({ stdout: "", stderr: "", code: 0, killed: false, ...fields });

/** Returns a fake `pi.exec` that records each call and answers the list read with `listed` and every other call with `run`. */
function makeExec(listed, run) {
  const calls = [];
  const exec = async (command, args) => {
    calls.push([command, ...args]);
    if (args[1] === "list") return makeRun({ stdout: JSON.stringify(listed) });
    return run;
  };
  return { calls, exec };
}

describe("drawProposal", () => {
  /** A row wider than the phone's 40 columns runs off the screen. */
  test("drawProposal fits 40 columns", () => {
    for (const proposal of [REFINEMENT, NEW_CARD]) {
      for (const view of ["proposal", "draft"]) {
        const { top, text } = drawProposal(proposal, { index: 0, total: 2 }, 40, view);

        const wide = [...top, ...text].filter((row) => row.length > 40);
        assert.deepEqual(wide, [], `${proposal.kind} ${view}`);
      }
    }
  });
});

describe("answerMoveToTodo", () => {
  /** `y` and `n` run the accept with no Enter, so a swapped or loose key moves a draft to todo against the user's answer. */
  test("answerMoveToTodo acts only on y, n, Esc", () => {
    const cases = [
      { id: "y", key: "y", isEscape: false, answer: { kind: "accept", toTodo: true } },
      { id: "n", key: "n", isEscape: false, answer: { kind: "accept", toTodo: false } },
      { id: "Esc", key: null, isEscape: true, answer: "back" },
      { id: "other key", key: "b", isEscape: false, answer: null },
    ];

    for (const { id, key, isEscape, answer } of cases) {
      assert.deepEqual(answerMoveToTodo(key, isEscape), answer, id);
    }
  });
});

describe("decideProposal", () => {
  /** Each decision must run its own hub command, and `--to-todo` only when the user picked the move. */
  test("decideProposal runs each choice's hub command", async () => {
    const cases = [
      { id: "accept", choice: { kind: "accept", toTodo: false }, last: ["hub", "proposal", "accept", "0a1b"] },
      { id: "accept to todo", choice: { kind: "accept", toTodo: true }, last: ["hub", "proposal", "accept", "0a1b", "--to-todo"] },
      { id: "edit", choice: { kind: "edit", file: "/s/0a1b.md" }, last: ["hub", "proposal", "edit", "0a1b", "/s/0a1b.md"] },
      { id: "decline", choice: { kind: "decline", reason: "too vague" }, last: ["hub", "proposal", "decline", "0a1b", "--reason", "too vague"] },
    ];

    for (const { id, choice, last } of cases) {
      const { calls, exec } = makeExec([REFINEMENT], makeRun({ stdout: "DEMO-12 rewritten\n" }));

      const result = await decideProposal(REFINEMENT, choice, exec);

      assert.deepEqual(calls.at(-1), last, id);
      assert.deepEqual(result, { ok: true, line: "DEMO-12 rewritten", reread: true }, id);
    }
  });

  /** Accept takes only an ID, so a proposal edited since the screen drew it must not be accepted unread. */
  test("decideProposal runs nothing when the proposal changed", async () => {
    const edited = { ...REFINEMENT, text: `${REFINEMENT.text}More text.\n` };
    const { calls, exec } = makeExec([edited], makeRun({}));

    const result = await decideProposal(REFINEMENT, { kind: "accept", toTodo: true }, exec);

    assert.deepEqual(calls, [["hub", "proposal", "list", "--json"]]);
    assert.deepEqual(result, { ok: false, line: CHANGED_LINE, reread: true });
  });
});

describe("editor handoff", () => {
  /** `$VISUAL` wins over `$EDITOR`, as other programs read them, and its words are arguments, not a shell line. */
  test("pickEditor takes VISUAL, then EDITOR, then vi", () => {
    assert.deepEqual(pickEditor({ VISUAL: "nvim -u NONE", EDITOR: "nano" }), { command: "nvim", args: ["-u", "NONE"] });
    assert.deepEqual(pickEditor({ EDITOR: "nano" }), { command: "nano", args: [] });
    assert.deepEqual(pickEditor({}), { command: "vi", args: [] });
  });

  /** A shell would run what `$EDITOR` holds, and a skipped `start` after a failed spawn leaves Pi dead. */
  test("runEditor restarts Pi after spawn without shell", () => {
    const made = [];
    const terminal = {
      stop: () => made.push("stop"),
      start: () => made.push("start"),
      write: () => made.push("write"),
      spawn: (command, args, options) => {
        made.push([command, args, options]);
        return { status: null, error: new Error("ENOENT") };
      },
    };

    const line = runEditor(terminal, { command: "nvim", args: ["-u", "NONE"] }, "/s/0a1b.md");

    assert.deepEqual(made, ["stop", "write", ["nvim", ["-u", "NONE", "/s/0a1b.md"], { stdio: "inherit" }], "start"]);
    assert.equal(line, "nvim did not start: ENOENT");
  });

  /** After a refused edit, `e` opens the same copy again, so writing the proposal over it would lose what the user typed. */
  test("writeEditCopy keeps the user's edit", (t) => {
    const folder = mkdtempSync(join(tmpdir(), "regent-qg-"));
    t.after(() => rmSync(folder, { recursive: true, force: true }));
    const file = writeEditCopy(folder, REFINEMENT);
    writeFileSync(file, "The user's own words.\n");

    const reopened = writeEditCopy(folder, REFINEMENT);

    assert.equal(reopened, file);
    assert.equal(readFileSync(file, "utf8"), "The user's own words.\n");
  });
});
