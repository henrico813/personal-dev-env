import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { readPlanLines } from "./usage.ts";

/** Returns the path of a fake `pde-quota` that prints its arguments, deleted when the test ends. */
function makeFakeQuota(t) {
  const parent = join(homedir(), ".local/state");
  mkdirSync(parent, { recursive: true });
  const dir = mkdtempSync(join(parent, "regent-usage-test."));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const path = join(dir, "pde-quota");
  writeFileSync(path, '#!/bin/sh\necho "$@"\n', { mode: 0o755 });
  return path;
}

describe("readPlanLines", () => {
  /** OpenCode draws plan lines 37 wide, so regent must ask for the same width to show the same lines. */
  test("asks pde-quota show for 37 columns", async (t) => {
    assert.deepEqual(await readPlanLines(makeFakeQuota(t)), ["Plan usage", "show --width 37"]);
  });

  /** Without pde-quota, /usage must still answer, or the user cannot tell it ran. */
  test("reports a missing pde-quota", async () => {
    assert.deepEqual(await readPlanLines("pde-quota-not-installed"), ["Plan usage", "pde-quota-not-installed show failed"]);
  });
});
