import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";

/** The script under test, run in its own process as a person runs it. */
const SCRIPT = fileURLToPath(new URL("./check-sessions.mjs", import.meta.url));

/** A session line with a made-up token, built from pieces so this file reads the same through masking. */
const LEAKED_LINE = JSON.stringify({ type: "message", text: "DEMO_TOKEN=" + "fake-token-" + "0123456789" });

/** A saved line that masking already changed. */
const MASKED_LINE = JSON.stringify({ type: "message", text: "DEMO_TOKEN=[redacted]" });

/** A saved line holding a private key that masking already hid, its markers split so this file reads the same through masking. */
const MASKED_KEY_LINE = JSON.stringify({
  type: "message",
  text: "-----BEGIN " + "PRIVATE KEY-----\n[redacted]\n-----END " + "PRIVATE KEY-----",
});

/** Writes a session file of `lines` in a new folder, removed after the test. */
function writeSessionFile(t, lines) {
  const dir = mkdtempSync(join(tmpdir(), "check-sessions-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, "session.jsonl");
  writeFileSync(file, lines.join("\n"));
  return file;
}

/** Runs the script on `files` and returns its exit status and output. */
const runCheck = (files) => spawnSync(process.execPath, [SCRIPT, ...files], { encoding: "utf8" });

describe("check-sessions", () => {
  /** Its output can reach a model, so it must show the count and never the secret line it counted. */
  test("check-sessions prints only the unmasked count", (t) => {
    const file = writeSessionFile(t, [MASKED_LINE, LEAKED_LINE, '{"type":"message","text":"done"}']);

    const run = runCheck([file]);

    assert.equal(run.stdout, "1\n");
    assert.equal(run.stderr, "");
  });

  /** A person runs it to find a saved secret, so it must fail on one and pass on masked files. */
  test("check-sessions exit code flags unmasked lines", (t) => {
    const leaked = writeSessionFile(t, [LEAKED_LINE]);
    const masked = writeSessionFile(t, [MASKED_LINE]);

    assert.equal(runCheck([masked, leaked]).status, 1);
    assert.equal(runCheck([masked]).status, 0);
  });

  /** A clean session must pass, and in a saved line the key's `\n` escapes let the key rule match masked text again. */
  test("check-sessions passes a masked private key", (t) => {
    const file = writeSessionFile(t, [MASKED_KEY_LINE]);

    assert.equal(runCheck([file]).stdout, "0\n");
  });

  /** Exit 1 means a saved secret, so a file it cannot read must exit 2 and name only that file. */
  test("check-sessions exits 2 on missing file", (t) => {
    const missing = join(dirname(writeSessionFile(t, [])), "missing.jsonl");

    const run = runCheck([missing]);

    assert.equal(run.status, 2);
    assert.equal(run.stderr, `check-sessions: cannot read ${missing}\n`);
  });
});
