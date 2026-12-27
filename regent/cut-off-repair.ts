/**
 * Repairs the hub's session files after a failed write, such as on a full
 * disk. A write cut short leaves a cut-off record, and the next record lands
 * on the same line. Pi's loader skips that whole line, which drops the next
 * record, often the user's message. A write that never happened leaves the
 * Claude transcript without a record that later records name as their
 * parent. Either can make the Claude bridge fail every prompt. Read
 * `registerCutOffRepair` first.
 */
import { createHash } from "node:crypto";
import { existsSync, readFileSync, realpathSync, renameSync, rmSync, statSync, truncateSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { isTranscriptBroken, parseObject, type Recording } from "./transcript-check.ts";

/** Where Pi and Claude Code keep their files, such as `~/.pi/agent` and `~/.claude`. */
export interface SessionDirs {
  agentDir: string;
  claudeDir: string;
}

/** The Claude transcript the bridge keeps for a Pi session. */
interface BridgeTranscript {
  path: string;
  /** The recording in the bridge's saved state, or null when the bridge would reject it. */
  recording: Recording | null;
}

/** Repairs the session's files when it opens and before each run, and shows a notice line for each repair. */
export function registerCutOffRepair(pi: ExtensionAPI, dirs: SessionDirs): void {
  pi.on("session_start", (_event, ctx) => repairAndNotify(ctx, dirs, true));
  pi.on("before_agent_start", (_event, ctx) => {
    repairAndNotify(ctx, dirs, false);
  });
}

/**
 * Repairs the Claude transcript, then the Pi session file. Shows one notice
 * when either had cut-off records, and one when the transcript was set aside
 * as broken.
 */
function repairAndNotify(ctx: ExtensionContext, dirs: SessionDirs, opening: boolean): void {
  try {
    // A truncate or a rename needs no free space, so the bridge recovers even when the disk is still full.
    const transcript = findBridgeTranscript(dirs, ctx.sessionManager.getSessionId());
    const fromBridge = transcript === null ? 0 : repairTranscript(transcript.path);
    const setAsideBroken = transcript === null ? false : setAsideIfBroken(transcript);
    const sessionFile = ctx.sessionManager.getSessionFile();
    const fromPi = sessionFile === undefined ? 0 : repairSessionFile(sessionFile);
    const skipped = fromBridge + fromPi;
    if (skipped > 0) {
      // Pi loaded the file before this repair, so its history lacks the kept records until it opens the session again.
      const piFileRepaired = fromPi > 0;
      const hint = opening && piFileRepaired ? "; /resume this session to load the rest" : "";
      const records = skipped === 1 ? "record" : "records";
      ctx.ui.notify(`regent: skipped ${skipped} cut-off ${records} from a failed write${hint}`, "warning");
    }
    if (setAsideBroken) ctx.ui.notify("regent: rebuilt a broken saved chat from Pi's copy", "warning");
  } catch (error) {
    ctx.ui.notify(`regent: saved chat check failed: ${error instanceof Error ? error.message : String(error)}`, "error");
  }
}

/** Rewrites a Pi session file without its cut-off records. Returns how many it skipped. */
function repairSessionFile(path: string): number {
  const text = readIfPresent(path);
  if (text === null) return 0;
  const { kept, skipped } = dropCutOffRecords(text);
  if (skipped > 0) replaceFile(path, kept);
  return skipped;
}

/**
 * Repairs a Claude transcript. Returns how many cut-off records it skipped.
 *
 * A cut-off last line is cut away in place, so Claude Code's next record
 * starts a new line. The bridge already reads past such a line, and its
 * saved state may name that record. A cut-off line with records after it
 * sets the file aside, so the bridge rebuilds it from Pi's history. The
 * rename works only while no Claude Code process writes the transcript
 * again before the bridge's next prompt.
 */
function repairTranscript(path: string): number {
  const bytes = readBytesIfPresent(path);
  if (bytes === null) return 0;
  const end = bytes.lastIndexOf(0x0a) + 1;
  const { skipped } = dropCutOffRecords(bytes.subarray(0, end).toString("utf8"));
  if (skipped > 0) {
    setAside(path, "cut-off");
    return skipped;
  }
  const lastLine = bytes.subarray(end).toString("utf8");
  if (lastLine.trim() === "" || parseObject(lastLine) !== null) return 0;
  truncateSync(path, end);
  return 1;
}

/** Sets a transcript aside when the bridge cannot use it, so the bridge rebuilds it from Pi's history. Returns whether it did. */
function setAsideIfBroken(transcript: BridgeTranscript): boolean {
  const text = readIfPresent(transcript.path);
  if (text === null) return false;
  if (!isTranscriptBroken(text, transcript.recording)) return false;
  setAside(transcript.path, "broken");
  return true;
}

/**
 * Renames a transcript to `<path>.<reason>-<UTC time>`, such as
 * `x.jsonl.broken-20261227T214700Z`. A name taken in the same second gets
 * `-2` and up, so no file set aside before is overwritten.
 */
function setAside(path: string, reason: string): void {
  const stamp = new Date().toISOString().replace(/[-:]|\.\d+/g, "");
  let target = `${path}.${reason}-${stamp}`;
  for (let n = 2; existsSync(target); n++) target = `${path}.${reason}-${stamp}-${n}`;
  renameSync(path, target);
}

/**
 * Drops cut-off records from JSONL text. A line that does not parse keeps
 * the last whole record on it, the one written after the cut.
 */
function dropCutOffRecords(text: string): { kept: string; skipped: number } {
  const kept: string[] = [];
  let skipped = 0;
  for (const line of text.split("\n")) {
    if (line.trim() === "") continue;
    if (parseObject(line) !== null) {
      kept.push(line);
      continue;
    }
    skipped += 1;
    const start = findLastRecordStart(line);
    if (start !== null) kept.push(line.slice(start));
  }
  return { kept: kept.map((line) => `${line}\n`).join(""), skipped };
}

/** Finds where the last whole record on a broken line starts, or null when the line holds only cut-off text. */
function findLastRecordStart(line: string): number | null {
  // A `{` inside the last record fails to parse, so the first match from the right is that record's start.
  for (let start = line.lastIndexOf("{"); start > 0; start = line.lastIndexOf("{", start - 1)) {
    if (parseObject(line.slice(start)) !== null) return start;
  }
  return null;
}

/**
 * Finds the Claude transcript the bridge keeps for a Pi session, or null.
 * Follows pi-claude-bridge 0.13.3 `src/session-store.ts`, which names the
 * state file after the session ID's SHA-256 in UTF-16LE.
 */
function findBridgeTranscript(dirs: SessionDirs, piSessionId: string): BridgeTranscript | null {
  const hash = createHash("sha256").update(piSessionId, "utf16le").digest("hex");
  const text = readIfPresent(join(dirs.agentDir, "claude-bridge", "sessions", `s-${hash}.json`));
  const state = text === null ? null : parseObject(text);
  if (typeof state?.ccSessionId !== "string" || typeof state.cwd !== "string") return null;
  const path = join(dirs.claudeDir, "projects", makeProjectFolderName(state.cwd), `${state.ccSessionId}.jsonl`);
  return { path, recording: readRecording(state) };
}

/** Reads the recording from the bridge's saved state, or null where the bridge's `validateRecording` would reject it. */
function readRecording(state: Record<string, unknown>): Recording | null {
  const { digests, uuids, cuttable } = state;
  if (!Array.isArray(digests)) return null;
  if (!Array.isArray(uuids)) return null;
  if (!Array.isArray(cuttable)) return null;
  const aligned = uuids.length === digests.length && cuttable.length === digests.length;
  if (!aligned) return null;
  for (let i = 0; i < digests.length; i++) {
    if (!isValidSlot(digests[i], uuids[i], cuttable[i])) return null;
  }
  // isValidSlot checked the type of every slot.
  return { uuids: uuids as (string | null)[], cuttable: cuttable as boolean[] };
}

/** Says whether one recording slot is valid, as the bridge checks it. A slot with no record cannot be cuttable. */
function isValidSlot(digest: unknown, uuid: unknown, cuttable: unknown): boolean {
  const namesRecord = typeof uuid === "string" && uuid.length > 0;
  const emptyAndUncut = uuid === null && cuttable === false;
  return typeof digest === "string" && typeof cuttable === "boolean" && (namesRecord || emptyAndUncut);
}

/** The folder name Claude Code gives a project, as `projectPathToHash` in cc-session-io 0.4.1 makes it. */
function makeProjectFolderName(cwd: string): string {
  let path = cwd;
  try {
    path = realpathSync(cwd);
  } catch {
    // A removed folder keeps its recorded path's name.
  }
  path = path.normalize("NFC");
  const name = path.replace(/[^a-zA-Z0-9]/g, "-");
  if (name.length <= 200) return name;
  let hash = 0;
  for (let i = 0; i < path.length; i++) hash = (hash << 5) - hash + path.charCodeAt(i) | 0;
  return `${name.slice(0, 200)}-${Math.abs(hash).toString(36)}`;
}

/** Reads a file, or returns null when it does not exist. */
function readIfPresent(path: string): string | null {
  return readBytesIfPresent(path)?.toString("utf8") ?? null;
}

/** Reads a file's bytes, or returns null when it does not exist. */
function readBytesIfPresent(path: string): Buffer | null {
  try {
    return readFileSync(path);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return null;
    throw error;
  }
}

/** Replaces a file in one rename, so a failed write, such as on a full disk, leaves the old file whole. */
function replaceFile(path: string, text: string): void {
  const temp = join(dirname(path), `.${basename(path)}.regent-tmp`);
  try {
    writeFileSync(temp, text, { mode: statSync(path).mode & 0o777 });
    renameSync(temp, path);
  } finally {
    rmSync(temp, { force: true });
  }
}
