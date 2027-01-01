import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, test } from "node:test";
import { makeArtifactService, makeScreenDeps, refreshReviewCount } from "./artifact-service.ts";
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

  /** A count kept after the list stops reading would show work that may be gone. */
  test("clears the count when the list read fails", async () => {
    let ok = true;
    const { service } = serviceWithOnePlan("DEMO-15 Count plan", (sessions) => (ok ? { ok: true, sessions } : { ok: false, message: "hub failed" }));
    await refreshReviewCount(service, "/run", false);
    const before = service.count.shown;

    ok = false;
    await refreshReviewCount(service, "/run", false);

    assert.equal(before, 1);
    assert.equal(service.count.shown, null);
  });

  /** A hub with no run folder has nothing waiting, so a count left over from before would mislead. */
  test("clears the count without a run", async () => {
    const service = makeArtifactService(hubSendWorks, mkdtempSync(join(ROOT, "state-")), null);
    service.count.latest = [];
    service.count.shown = 3;

    await refreshReviewCount(service, null, false);

    assert.equal(service.count.shown, null);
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
