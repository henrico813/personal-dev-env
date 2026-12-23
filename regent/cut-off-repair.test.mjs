import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { registerCutOffRepair } from "./cut-off-repair.ts";

/** The Pi session's ID. */
const PI_SESSION_ID = "demo-session";

/** The bridge's state file for that session, named after the SHA-256 of the ID in UTF-16LE. */
const STATE_FILE = "s-be1d976e26eab2c669513765dfb4ea425d917c150fecaf32c9503a909e2329cc.json";

/** The Claude session the bridge records for the Pi session. */
const CC_SESSION_ID = "11111111-2222-3333-4444-555555555555";

/** A Pi session file's first line. */
const HEADER = '{"type":"session","id":"demo-session"}';

/** A reply that both the cut-off result and the user's message follow. */
const ASSISTANT = '{"type":"message","id":"a1","parentId":null,"message":{"role":"assistant","content":[]}}';

/** The reply to the user's message, which Pi links to it by `parentId`. */
const REPLY = '{"type":"message","id":"c3","parentId":"b2","message":{"role":"assistant","content":[]}}';

/** A tool result that a full disk cut short, with no newline after it. */
const CUT_RESULT = '{"type":"message","id":"x9","parentId":"a1","message":{"role":"toolResult","content":[{"type":"text","text":"disk us';

/** The user's next message, which Pi wrote onto the cut-off result's line. */
const USER_MESSAGE = '{"type":"message","id":"b2","parentId":"a1","message":{"role":"user","content":"Make space"}}';

/** Writes a Pi session file, the bridge's state file and a Claude transcript under a temporary folder. */
function makeSessionFiles(t, { piLines, transcriptLines }) {
  const root = mkdtempSync(join(tmpdir(), "cut-off-repair-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dirs = { agentDir: join(root, "agent"), claudeDir: join(root, "claude") };
  const cwd = join(root, "hub");
  mkdirSync(cwd);
  const sessionFile = join(root, "session.jsonl");
  writeFileSync(sessionFile, `${piLines.join("\n")}\n`);
  const stateDir = join(dirs.agentDir, "claude-bridge", "sessions");
  mkdirSync(stateDir, { recursive: true });
  writeFileSync(join(stateDir, STATE_FILE), JSON.stringify({ ccSessionId: CC_SESSION_ID, cwd }));
  // Claude Code names the project folder after its real path.
  const projectDir = join(dirs.claudeDir, "projects", realpathSync(cwd).replace(/[^a-zA-Z0-9]/g, "-"));
  mkdirSync(projectDir, { recursive: true });
  const transcript = join(projectDir, `${CC_SESSION_ID}.jsonl`);
  writeFileSync(transcript, `${transcriptLines.join("\n")}\n`);
  return { dirs, sessionFile, transcript };
}

/** Registers the repair on a stand-in Pi, runs its `before_agent_start` handler on `files`, and returns each notice. */
function runBeforeAgentStart(files) {
  const handlers = new Map();
  registerCutOffRepair({ on: (name, handler) => handlers.set(name, handler) }, files.dirs);
  const notices = [];
  const ctx = {
    sessionManager: { getSessionFile: () => files.sessionFile, getSessionId: () => PI_SESSION_ID },
    ui: { notify: (text, level) => notices.push({ text, level }) },
  };
  handlers.get("before_agent_start")({ type: "before_agent_start" }, ctx);
  return notices;
}

describe("registerCutOffRepair", () => {
  /**
   * Pi's loader skips a line that does not parse, so a reload would lose the
   * user's message and cut the history at it. The bridge fails every prompt
   * until its transcript is gone, and then rebuilds it from Pi's history.
   */
  test("repairs both files and shows one notice", (t) => {
    const files = makeSessionFiles(t, {
      piLines: [HEADER, ASSISTANT, CUT_RESULT + USER_MESSAGE, REPLY],
      transcriptLines: ['{"type":"user","uuid":"u1"}', '{"type":"assistant","uuid":"u2","message":{"con{"type":"user","uuid":"u3"}'],
    });

    const notices = runBeforeAgentStart(files);

    assert.equal(readFileSync(files.sessionFile, "utf8"), `${[HEADER, ASSISTANT, USER_MESSAGE, REPLY].join("\n")}\n`);
    assert.equal(existsSync(files.transcript), false);
    assert.deepEqual(notices, [{ text: "regent: skipped 2 cut-off records from a failed write", level: "warning" }]);
  });

  /**
   * A live Claude Code process writes its next record under the same name, so
   * a moved transcript comes back with only that record. The bridge then fails
   * every prompt, since its saved state names records that the file lacks.
   */
  test("cuts a cut-off last transcript line in place", (t) => {
    const files = makeSessionFiles(t, { piLines: [HEADER, ASSISTANT, REPLY], transcriptLines: ['{"type":"user","uuid":"u1"}'] });
    writeFileSync(files.transcript, '{"type":"user","uuid":"u1"}\n{"type":"assistant","uuid":"u2","message":{"con');

    const notices = runBeforeAgentStart(files);

    assert.equal(readFileSync(files.transcript, "utf8"), '{"type":"user","uuid":"u1"}\n');
    assert.deepEqual(notices, [{ text: "regent: skipped 1 cut-off record from a failed write", level: "warning" }]);
  });

  /** A needless move would cost the bridge its prompt cache on every prompt, and show a false notice. */
  test("leaves whole files untouched", (t) => {
    const files = makeSessionFiles(t, { piLines: [HEADER, ASSISTANT, REPLY], transcriptLines: ['{"type":"user","uuid":"u1"}'] });

    const notices = runBeforeAgentStart(files);

    assert.equal(readFileSync(files.sessionFile, "utf8"), `${[HEADER, ASSISTANT, REPLY].join("\n")}\n`);
    assert.equal(existsSync(files.transcript), true);
    assert.deepEqual(notices, []);
  });
});
