import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { askAntigravityUsage, readAntigravityUsage } from "../../chezmoi/dot_config/opencode/pde-usage/quota/antigravity.js";

/**
 * An `agy usage --json` reply in the shape the reader expects. No real run
 * was saved yet, so its field names come from Antigravity's app.
 */
const usageReply = JSON.parse(readFileSync(new URL("samples/quota/antigravity-usage.json", import.meta.url), "utf8"));

/** Returns the path of a fake `agy` that prints `output` to stderr and exits with `status`. */
function makeFakeAgy(t, output, status) {
  const dir = mkdtempSync(join(tmpdir(), "pde-quota-agy-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const path = join(dir, "agy");
  writeFileSync(path, `#!/bin/sh\necho ${JSON.stringify(output)} >&2\nexit ${status}\n`, { mode: 0o755 });
  return path;
}

describe("readAntigravityUsage", () => {
  /** Antigravity reports the share left, so a used share read the wrong way round shows an empty plan as full. */
  test("turns share left into used windows", () => {
    assert.deepEqual(readAntigravityUsage(usageReply), {
      ok: true,
      windows: [
        { name: "Gemini 5-hour", usedPercent: 38, resetsAt: Date.UTC(2026, 10, 13, 12, 0) },
        { name: "Gemini weekly", usedPercent: 10, resetsAt: Date.UTC(2026, 10, 18, 2, 0) },
        { name: "Claude weekly", usedPercent: 75, resetsAt: Date.UTC(2026, 10, 18, 2, 0) },
      ],
    });
  });
});

describe("askAntigravityUsage", () => {
  /** `no-login` shows `not signed in`, which tells the user the one step that fixes the line. */
  test("codes signed-out agy as no-login", async (t) => {
    const agy = makeFakeAgy(t, "Error: not signed in. Run agy login.", 1);

    assert.deepEqual(await askAntigravityUsage({ command: agy }), { ok: false, code: "no-login" });
  });
});
