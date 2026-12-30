import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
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

/** The first record of a Claude transcript's parent chain, the user's message. */
const CC_USER = '{"type":"user","uuid":"u1","parentUuid":null}';

/** Claude's reply to it. */
const CC_REPLY = '{"type":"assistant","uuid":"a2","parentUuid":"u1"}';

/** The user's next message and Claude's reply, which carry the chain on. */
const CC_NEXT = ['{"type":"user","uuid":"u3","parentUuid":"a2"}', '{"type":"assistant","uuid":"a4","parentUuid":"u3"}'];

/** A message the user sent while Claude worked, which the bridge's recording names by its `source_uuid`. */
const CC_QUEUED = '{"type":"attachment","uuid":"q5","parentUuid":"a4","attachment":{"type":"queued_command","source_uuid":"s5"}}';

/** The notice for a transcript set aside as broken. */
const REBUILT = { text: "regent: rebuilt a broken saved chat from Pi's copy", level: "warning" };

/** A bridge recording whose slots name `uuids`, each one cuttable unless `cuttable` says otherwise. */
function makeRecording(uuids, cuttable = uuids.map(() => true)) {
  return { digests: uuids.map((_, i) => `digest-${i}`), uuids, cuttable };
}

/** Writes a Pi session file, the bridge's state file with an optional recording, and a Claude transcript under a temporary folder. */
function makeSessionFiles(t, { piLines, transcriptLines, recording = {} }) {
  const root = mkdtempSync(join(tmpdir(), "cut-off-repair-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dirs = { agentDir: join(root, "agent"), claudeDir: join(root, "claude") };
  const cwd = join(root, "hub");
  mkdirSync(cwd);
  const sessionFile = join(root, "session.jsonl");
  writeFileSync(sessionFile, `${piLines.join("\n")}\n`);
  const stateDir = join(dirs.agentDir, "claude-bridge", "sessions");
  mkdirSync(stateDir, { recursive: true });
  writeFileSync(join(stateDir, STATE_FILE), JSON.stringify({ ccSessionId: CC_SESSION_ID, cwd, ...recording }));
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

/** Reads each transcript set aside as broken next to `transcript`, oldest first. */
function readSetAsideTranscripts(transcript) {
  const folder = dirname(transcript);
  const names = readdirSync(folder).filter((name) => name.startsWith(`${basename(transcript)}.broken-`));
  return names.sort().map((name) => readFileSync(join(folder, name), "utf8"));
}

/** Transcripts with recordings that pi-claude-bridge 0.13.3 uses with no error. */
const HEALTHY_TRANSCRIPTS = [
  {
    id: "chain-with-queued-message",
    transcriptLines: [CC_USER, CC_REPLY, ...CC_NEXT, CC_QUEUED],
    recording: makeRecording(["u1", "a2", "u3", "a4", "s5"]),
  },
  {
    // Claude Code saved a reply of two blocks as one record, and the bridge names block 1 by its own uuid.
    id: "slot-names-block-of-record",
    transcriptLines: [CC_USER, '{"type":"assistant","uuid":"77777777-0000-0000-0000-777777777777","parentUuid":"u1","message":{"content":[{},{}]}}'],
    recording: makeRecording(["u1", "77777777-0000-0000-0000-000000000001"]),
  },
  {
    // A cut at the second slot would throw, since b3 is off the chain, but the bridge never cuts there.
    id: "uncuttable-slot-off-chain",
    transcriptLines: [CC_USER, '{"type":"assistant","uuid":"b3","parentUuid":"u1"}', CC_REPLY],
    recording: makeRecording(["u1", "b3", "a2"], [true, false, true]),
  },
];

/** Transcripts that pi-claude-bridge 0.13.3 can fail every prompt on, though each line parses. */
const BROKEN_TRANSCRIPTS = [
  {
    // A failed write dropped a record that the next record names as its parent.
    id: "missing-parent",
    transcriptLines: [CC_USER, CC_REPLY, '{"type":"user","uuid":"u4","parentUuid":"lost"}'],
  },
  {
    // The bridge throws "absent from the transcript".
    id: "recorded-record-absent",
    transcriptLines: [CC_USER, CC_REPLY],
    recording: makeRecording(["u1", "lost"]),
  },
  {
    // The bridge throws "not on the primary parent chain", since b3 branches off u1 and is the last record.
    id: "recorded-record-off-chain",
    transcriptLines: [CC_USER, CC_REPLY, '{"type":"assistant","uuid":"b3","parentUuid":"u1"}'],
    recording: makeRecording(["u1", "a2"]),
  },
  {
    // The bridge throws "later pi content", since the recording's second slot comes first in the file.
    id: "later-record-inside-cut",
    transcriptLines: [CC_USER, CC_REPLY],
    recording: makeRecording(["a2", "u1"], [true, false]),
  },
];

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
  for (const { id, transcriptLines, recording } of HEALTHY_TRANSCRIPTS) {
    test(`leaves whole files untouched and silent: ${id}`, (t) => {
      const files = makeSessionFiles(t, { piLines: [HEADER, ASSISTANT, REPLY], transcriptLines, recording });

      const notices = runBeforeAgentStart(files);

      assert.equal(readFileSync(files.sessionFile, "utf8"), `${[HEADER, ASSISTANT, REPLY].join("\n")}\n`);
      assert.equal(existsSync(files.transcript), true);
      assert.deepEqual(notices, []);
    });
  }

  /**
   * The bridge rebuilds a missing transcript from Pi's history, so the prompt
   * runs. Pi's session file holds the user's messages and must not change,
   * and the set-aside copy keeps the old transcript for a look by hand.
   */
  for (const { id, transcriptLines, recording } of BROKEN_TRANSCRIPTS) {
    test(`sets aside only a broken transcript: ${id}`, (t) => {
      const piLines = [HEADER, ASSISTANT, USER_MESSAGE, REPLY];
      const files = makeSessionFiles(t, { piLines, transcriptLines, recording });

      const notices = runBeforeAgentStart(files);

      assert.equal(existsSync(files.transcript), false);
      assert.deepEqual(readSetAsideTranscripts(files.transcript), [`${transcriptLines.join("\n")}\n`]);
      assert.equal(readFileSync(files.sessionFile, "utf8"), `${piLines.join("\n")}\n`);
      assert.deepEqual(notices, [REBUILT]);
    });
  }

  /** An older set-aside transcript may be the only copy of Claude's records, such as the one a hand repair left. */
  test("keeps an older set-aside transcript", (t) => {
    const first = [CC_USER, '{"type":"assistant","uuid":"a2","parentUuid":"lost"}'];
    const second = [CC_USER, CC_REPLY, '{"type":"user","uuid":"u3","parentUuid":"gone"}'];
    const files = makeSessionFiles(t, { piLines: [HEADER, ASSISTANT, REPLY], transcriptLines: first });
    runBeforeAgentStart(files);
    writeFileSync(files.transcript, `${second.join("\n")}\n`);

    runBeforeAgentStart(files);

    assert.deepEqual(readSetAsideTranscripts(files.transcript), [`${first.join("\n")}\n`, `${second.join("\n")}\n`]);
  });
});
