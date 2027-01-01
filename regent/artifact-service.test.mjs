import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, test } from "node:test";
import { findHubRun, makeArtifactService, makeScreenDeps, refreshReviewCount } from "./artifact-service.ts";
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
  /** A decision the hub did not deliver must keep its row, or the user thinks the worker heard it. */
  for (const { name, exec, outcome, saved } of [
    { name: "sent", exec: hubSendWorks, outcome: "sent", saved: "approved" },
    { name: "not sent", exec: async () => ({ stdout: "", stderr: "not sent retry-worker: no such agent", code: 1, killed: false }), outcome: "not-sent", saved: undefined },
  ]) {
    test(`saves a decision only when sent: ${name}`, async () => {
      const stateHome = mkdtempSync(join(ROOT, "state-"));
      const path = join(ROOT, `DEMO-12 Retry ${name}.md`);
      writeFileSync(path, "# Plan\n");
      const artifact = { kind: "plan", label: "DEMO-12 Retry uploads", source: { kind: "file", path } };
      const deps = await makeScreenDeps(makeArtifactService(exec, stateHome, null), "/run");

      const result = await deps.decide({ session: "retry-worker", fileName: "DEMO-12 Retry uploads.md", decision: "approved" }, artifact);
      const restarted = await makeArtifactService(exec, stateHome, null).store;

      assert.equal(result.outcome, outcome);
      assert.equal(restarted.find(path)?.decision, saved);
    });
  }
});

describe("refreshReviewCount", () => {
  /** A plan file waiting in one session, and a service whose list read gives `list()`. */
  function serviceWithOnePlan(name, list) {
    const path = join(ROOT, `${name}.md`);
    writeFileSync(path, "# Plan\n");
    const artifact = { kind: "plan", label: name, source: { kind: "file", path } };
    const service = makeArtifactService(hubSendWorks, mkdtempSync(join(ROOT, "state-")), null);
    const sessions = [{ name: "retry-worker", card: "DEMO-13", artifacts: [artifact] }];
    service.reader = { readList: async () => list(sessions) };
    return { service, artifact };
  }

  /** The footer's `N art` must fall the moment the user decides, and stay down on the next read. */
  test("drops the count after a decision", async () => {
    const { service, artifact } = serviceWithOnePlan("DEMO-13 Count plan", (sessions) => ({ ok: true, sessions }));
    await refreshReviewCount(service, "/run", false);
    const before = service.count.shown;
    const deps = await makeScreenDeps(service, "/run");

    await deps.decide({ session: "retry-worker", fileName: "DEMO-13 Count plan.md", decision: "approved" }, artifact);
    const afterDecision = service.count.shown;
    await refreshReviewCount(service, "/run", false);

    assert.equal(before, 1);
    assert.equal(afterDecision, null);
    assert.equal(service.count.shown, null);
  });
});

describe("findHubRun", () => {
  /** Workers get HUB_RUN too, so a worker that listed artifacts would poll the hub's cards and show a stale count. */
  test("gives the run only to the hub's pane", async () => {
    const run = mkdtempSync(join(ROOT, "run-"));
    writeFileSync(join(run, ".recorded-hub.json"), JSON.stringify({ pane_id: "hub-pane", program: "opencode" }));

    assert.equal(await findHubRun(run, "hub-pane"), run);
    assert.equal(await findHubRun(run, "worker-pane"), null);
    assert.equal(await findHubRun(mkdtempSync(join(ROOT, "run-")), "hub-pane"), null);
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
