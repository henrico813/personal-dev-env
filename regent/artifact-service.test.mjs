import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, test } from "node:test";
import { makeArtifactService, makeScreenDeps } from "./artifact-service.ts";
import { makeProcessExec } from "./exec.ts";

/** A scratch folder for every test here, removed after them. */
const ROOT = mkdtempSync(join(tmpdir(), "regent-service-"));
after(() => rmSync(ROOT, { recursive: true, force: true }));

/** A fake `exec` where `hub send` works and every other command fails. */
async function hubSendWorks(command, args) {
  const isSend = command === "hub" && args[0] === "send";
  return isSend ? { stdout: "sent retry-worker\n", stderr: "", code: 0, killed: false } : { stdout: "", stderr: "no", code: 1, killed: false };
}

describe("makeScreenDeps", () => {
  /** A decision must outlive the screen's host, or an approved plan comes back after each restart. */
  test("keeps a sent decision after a restart", async () => {
    const stateHome = mkdtempSync(join(ROOT, "state-"));
    const path = join(ROOT, "DEMO-12 Retry uploads.md");
    writeFileSync(path, "# Plan\n");
    const artifact = { kind: "plan", label: "DEMO-12 Retry uploads", source: { kind: "file", path } };
    const deps = await makeScreenDeps(makeArtifactService(hubSendWorks, stateHome, null), "/run");

    const result = await deps.decide({ session: "retry-worker", fileName: "DEMO-12 Retry uploads.md", decision: "approved" }, artifact);
    const restarted = await makeArtifactService(hubSendWorks, stateHome, null).store;

    assert.equal(result.outcome, "sent");
    assert.equal(restarted.find(path)?.decision, "approved");
  });
});

describe("makeProcessExec", () => {
  /** The screens read a failed command from its result, so a program that cannot start must not throw. */
  test("gives code 1 for a missing program", async () => {
    const result = await makeProcessExec()("regent-no-such-program", []);

    assert.equal(result.code, 1);
    assert.match(result.stderr, /ENOENT/);
  });
});
