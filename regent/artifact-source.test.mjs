import assert from "node:assert/strict";
import { mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, test } from "node:test";
import { sendComment, sendDecision } from "./artifact-send.ts";
import { readArtifact, readArtifactList, saveArtifactDecision } from "./artifact-source.ts";

/** A scratch folder for every test here, removed after them. */
const ROOT = realpathSync(mkdtempSync(join(tmpdir(), "regent-artifacts-")));
after(() => rmSync(ROOT, { recursive: true, force: true }));

/** A command result that succeeded and printed `stdout`. */
function ok(stdout) {
  return { stdout, stderr: "", code: 0, killed: false };
}

/** A fake `exec` whose `answer(command, args)` returns each result. */
function fakeExec(answer) {
  return async (command, args) => answer(command, args);
}

describe("readArtifact", () => {
  /**
   * Artifacts may come from any folder (worktree, vault, scratch or hub
   * body store). Reading must mask secrets and private key bodies and
   * expand tabs while keeping line numbers exact for comments.
   */
  test("cleans controls and masks secrets", async () => {
    const file = join(ROOT, "sample.diff");
    const keyBegin = `-----BEGIN ${"PRIVATE KEY"}-----`;
    const keyEnd = `-----END ${"PRIVATE KEY"}-----`;
    writeFileSync(
      file,
      [
        "+const api_token = 'supersecretvalue123';",
        keyBegin,
        "MIIBVQIBADANBgkqhkiG9w0BAQEFAASC",
        keyEnd,
        "plain line\twith tab",
      ].join("\n"),
    );

    const read = await readArtifact(file);

    assert.deepEqual(read, {
      ok: true,
      lines: [
        "+const api_token = '[redacted]';",
        keyBegin,
        "[redacted]",
        keyEnd,
        "plain line  with tab",
      ],
    });
  });

  /**
   * Binary files and files over 2 MB must be refused so the viewer
   * never hangs or prints raw bytes.
   */
  test("refuses binary and oversized files", async () => {
    const binary = join(ROOT, "bin.dat");
    const big = join(ROOT, "big.txt");
    writeFileSync(binary, Buffer.from([65, 0, 66]));
    writeFileSync(big, "x".repeat(2_000_001));

    const binRead = await readArtifact(binary);
    const bigRead = await readArtifact(big);

    assert.deepEqual(binRead, { ok: false, message: "bin.dat is not text" });
    assert.deepEqual(bigRead, { ok: false, message: "big.txt is too large to read here" });
  });
});

describe("readArtifactList", () => {
  /**
   * Regent must poll `hub artifacts --json` (without `--all`), keep the
   * caller's `own_session` name, preserve hub vs worker ownership and
   * keep linked sibling parts.
   */
  test("parses hub artifacts JSON by session", async () => {
    const calls = [];
    const payload = {
      own_session: "kanban-hub-9",
      artifacts: [
        {
          id: "a2",
          title: "Login diff",
          kind: "diff",
          path: "/state/hub/artifacts/a2.diff",
          stored: true,
          session: "kanban-hub-9",
          owner: "hub",
          card: "DEMO-12",
          created_at: "2027-01-01T10:00:00Z",
          updated_at: "2027-01-01T10:00:00Z",
          modified_ms: 200,
          missing: null,
          parts: [],
          decision: null,
          waiting: true,
        },
        {
          id: "a1",
          title: "DEMO-12 Plan",
          kind: "plan",
          path: "/notes/DEMO-12 Plan.md",
          stored: false,
          session: "demo-12-plan",
          owner: "worker",
          card: "DEMO-12",
          created_at: "2027-01-01T09:00:00Z",
          updated_at: "2027-01-01T09:00:00Z",
          modified_ms: 100,
          missing: null,
          parts: [{ title: "UI", path: "/notes/DEMO-12 Plan - UI.md" }],
          decision: { state: "rejected", at: "2027-01-01T09:30:00Z", modified_ms: 90 },
          waiting: true,
        },
      ],
    };
    const exec = fakeExec((command, args) => {
      calls.push([command, ...args]);
      return ok(JSON.stringify(payload));
    });

    const list = await readArtifactList(exec);

    assert.deepEqual(calls, [["hub", "artifacts", "--json"]]);
    assert.equal(list.ok, true);
    assert.equal(list.ownSession, "kanban-hub-9");
    assert.equal(list.sessions.length, 2);
    assert.equal(list.sessions[0].owner, "hub");
    assert.equal(list.sessions[0].artifacts[0].kind, "diff");
    assert.equal(list.sessions[1].owner, "worker");
    assert.equal(list.sessions[1].artifacts[0].parts[0].label, "UI");
  });

  /** A failed `hub artifacts` call must return a failure screen, never an empty list. */
  test("fails when hub artifacts exits nonzero", async () => {
    const exec = fakeExec(() => ({ stdout: "", stderr: "hub: corrupt store\n", code: 1, killed: false }));

    const list = await readArtifactList(exec);

    assert.deepEqual(list, { ok: false, step: "artifacts", message: "corrupt store" });
  });

  /**
   * Agent-supplied titles and missing reasons from `artifacts.json`
   * must have terminal escape bytes cleaned before drawing or sending.
   */
  test("cleans terminal controls from artifact labels", async () => {
    const payload = {
      own_session: "kanban-hub-9",
      artifacts: [
        {
          id: "a1",
          title: "Bad\x1b[31mTitle",
          kind: "doc",
          path: "/notes/a1.md",
          stored: false,
          session: "demo-1",
          owner: "worker",
          card: null,
          modified_ms: 100,
          missing: "gone\x1b[2J",
          parts: [{ title: "Part\x1b[32m1", path: "/notes/a1 - p1.md" }],
          decision: null,
          waiting: true,
        },
      ],
    };
    const exec = fakeExec(() => ok(JSON.stringify(payload)));

    const list = await readArtifactList(exec);

    assert.equal(list.ok, true);
    const item = list.sessions[0].artifacts[0];
    assert.equal(item.label, "Bad?[31mTitle");
    assert.equal(item.source.reason, "gone?[2J");
    assert.equal(item.parts[0].label, "Part?[32m1");
  });
});

describe("saveArtifactDecision", () => {
  /**
   * Decisions must go through `hub artifacts decide` with the file's
   * change time so concurrent hubs lock and merge cleanly.
   */
  test("passes artifact id, decision and modified time", async () => {
    const calls = [];
    const exec = fakeExec((command, args) => {
      calls.push([command, ...args]);
      return ok("a1 rejected: Plan\n");
    });

    const failure = await saveArtifactDecision(exec, "a1", "rejected", 1234.9);

    assert.equal(failure, null);
    assert.deepEqual(calls, [["hub", "artifacts", "decide", "a1", "rejected", "--modified-ms", "1234"]]);
  });
});

describe("sendComment and sendDecision", () => {
  /** Sample worker-owned comment target. */
  const workerComment = {
    artifactId: "a1",
    title: "DEMO-12 Plan",
    session: "demo-12-plan",
    owner: "worker",
    path: "/notes/DEMO-12 Plan.md",
    fileName: "DEMO-12 Plan.md",
    stored: false,
    scope: { kind: "line", line: 4 },
    text: "clarify step 2",
  };

  /**
   * Artifacts added by this running hub must deliver straight into this
   * hub's Pi chat without running `hub send`.
   */
  test("delivers same hub artifacts to hub chat", async () => {
    const hubMessages = [];
    const exec = fakeExec(() => {
      throw new Error("should not run hub send");
    });

    const result = await sendComment(
      { ...workerComment, owner: "hub", session: "kanban-hub-9" },
      "kanban-hub-9",
      null,
      exec,
      (text) => hubMessages.push(text),
    );

    assert.deepEqual(result, { outcome: "sent", line: "sent to the hub chat" });
    assert.equal(hubMessages.length, 1);
    assert.match(hubMessages[0], /^Regent: the user commented on an artifact in \/artifacts\./);
  });

  /**
   * Because all hubs share one store, rejecting an artifact added by
   * another running hub must reach that hub via `hub send`, not dump
   * into the current hub's chat.
   */
  test("routes other hub decision via hub send", async () => {
    const calls = [];
    const exec = fakeExec((command, args) => {
      calls.push([command, ...args]);
      return ok("sent kanban-hub-1\n");
    });

    const result = await sendDecision(
      { ...workerComment, owner: "hub", session: "kanban-hub-1", decision: "rejected" },
      "auto-hub-2",
      "/state/herdr-hub.abc",
      exec,
      () => {
        throw new Error("must not deliver another hub's artifact to this chat");
      },
    );

    assert.deepEqual(result, { outcome: "sent", line: "sent kanban-hub-1" });
    assert.equal(calls[0][0], "hub");
    assert.equal(calls[0][1], "send");
    assert.equal(calls[0][2], "kanban-hub-1");
  });

  /**
   * When a worker or old hub session closed after adding an artifact,
   * `y`/`n` and comments must fall back to this hub's chat instead of
   * trapping the item.
   */
  test("routes gone session decision to hub chat", async () => {
    const hubMessages = [];
    const exec = fakeExec(() => ({
      stdout: "",
      stderr: "hub: not sent demo-12-plan: the session is gone\n",
      code: 1,
      killed: false,
    }));

    const result = await sendDecision(
      { ...workerComment, decision: "approved" },
      "kanban-hub-9",
      "/state/herdr-hub.abc",
      exec,
      (text) => hubMessages.push(text),
    );

    assert.deepEqual(result, { outcome: "sent", line: "session gone; sent to the hub chat" });
    assert.equal(hubMessages.length, 1);
    assert.match(hubMessages[0], /Session: demo-12-plan is gone, so regent sent this to you instead\./);
  });

  /**
   * Active worker deliveries must pass `--run` and one message argument
   * to `hub send` without touching the hub chat.
   */
  test("sends active worker comments via hub send", async () => {
    const calls = [];
    const exec = fakeExec((command, args) => {
      calls.push([command, ...args]);
      return ok("sent demo-12-plan\n");
    });

    const result = await sendComment(workerComment, "kanban-hub-9", "/state/herdr-hub.abc", exec, () => {
      throw new Error("should not deliver to hub");
    });

    assert.deepEqual(result, { outcome: "sent", line: "sent demo-12-plan" });
    assert.equal(calls[0][0], "hub");
    assert.equal(calls[0][1], "send");
    assert.equal(calls[0][2], "demo-12-plan");
    assert.equal(calls[0][4], "--run");
    assert.equal(calls[0][5], "/state/herdr-hub.abc");
  });

  /** Only `not-sent` may offer a retry. A throw may come after the send arrived, so it must read as `unsure`. */
  test("sendComment reads a throw as unsure", async () => {
    const exec = fakeExec(() => {
      throw new Error("exec gone");
    });

    const result = await sendComment(workerComment, "kanban-hub-9", "/state/herdr-hub.abc", exec, () => {});

    assert.equal(result.outcome, "unsure");
  });
});
