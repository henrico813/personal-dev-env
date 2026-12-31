import assert from "node:assert/strict";
import { mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, test } from "node:test";
import { findDecisionFile, openDecisionStore } from "./artifact-decisions.ts";

/** A scratch folder for every test here, removed after them. */
const ROOT = mkdtempSync(join(tmpdir(), "regent-decisions-"));
after(() => rmSync(ROOT, { recursive: true, force: true }));

describe("openDecisionStore", () => {
  /**
   * Pi reloads after every regent install, so a decision kept only in
   * memory would bring every reviewed file back into the list. The
   * saved change time is what lets a rejected file come back once its
   * agent changes it.
   */
  test("keeps a decision after a reload", async () => {
    const note = join(ROOT, "DESIGN-Retry.md");
    writeFileSync(note, "# Retry\n");
    const file = findDecisionFile(join(ROOT, "state"));
    const first = await openDecisionStore(file, () => 1_000);

    const failure = await first.record(note, "rejected");
    const reloaded = await openDecisionStore(file);

    assert.equal(failure, null);
    assert.deepEqual(reloaded.find(note), { decision: "rejected", at: 1_000, modified: statSync(note).mtimeMs });
  });
});
