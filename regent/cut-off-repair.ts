/**
 * Repairs the hub's session files after a full disk cut a write short. Such
 * a write leaves a cut-off record, and the next record lands on the same
 * line. Pi's loader skips that whole line, which drops the next record,
 * often the user's message. The Claude bridge fails every prompt on it.
 * Read `registerCutOffRepair` first.
 */
import { createHash } from "node:crypto";
import { readFileSync, realpathSync, renameSync, rmSync, statSync, truncateSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

/** Where Pi and Claude Code keep their files, such as `~/.pi/agent` and `~/.claude`. */
export interface SessionDirs {
  agentDir: string;
  claudeDir: string;
}

/** Repairs the session's files when it opens and before each run, and says so in one line. */
export function registerCutOffRepair(pi: ExtensionAPI, dirs: SessionDirs): void {
  pi.on("session_start", (_event, ctx) => repairAndNotify(ctx, dirs, true));
  pi.on("before_agent_start", (_event, ctx) => {
    repairAndNotify(ctx, dirs, false);
  });
}

/** Repairs the Claude transcript, then the Pi session file, and shows one notice when either had a cut-off record. */
function repairAndNotify(ctx: ExtensionContext, dirs: SessionDirs, opening: boolean): void {
  try {
    // A truncate or a rename needs no free space, so the bridge recovers even when the disk is still full.
    const transcript = findBridgeTranscript(dirs, ctx.sessionManager.getSessionId());
    const fromBridge = transcript === null ? 0 : repairTranscript(transcript);
    const sessionFile = ctx.sessionManager.getSessionFile();
    const fromPi = sessionFile === undefined ? 0 : repairSessionFile(sessionFile);
    const skipped = fromBridge + fromPi;
    if (skipped === 0) return;
    // Pi loaded the file before this repair, so its history lacks the kept records until it opens the session again.
    const hint = opening && fromPi > 0 ? "; /resume this session to load the rest" : "";
    const records = skipped === 1 ? "record" : "records";
    ctx.ui.notify(`regent: skipped ${skipped} cut-off ${records} from a failed write${hint}`, "warning");
  } catch (error) {
    ctx.ui.notify(`regent: cut-off record check failed: ${error instanceof Error ? error.message : String(error)}`, "error");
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
 * moves the file to `<path>.cut-off`, so the bridge rebuilds it from Pi's
 * history. The rename works only while no Claude Code process writes the
 * transcript again before the bridge's next prompt.
 */
function repairTranscript(path: string): number {
  const bytes = readBytesIfPresent(path);
  if (bytes === null) return 0;
  const end = bytes.lastIndexOf(0x0a) + 1;
  const { skipped } = dropCutOffRecords(bytes.subarray(0, end).toString("utf8"));
  if (skipped > 0) {
    renameSync(path, `${path}.cut-off`);
    return skipped;
  }
  const lastLine = bytes.subarray(end).toString("utf8");
  if (lastLine.trim() === "" || parseObject(lastLine) !== null) return 0;
  truncateSync(path, end);
  return 1;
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

/** Parses a JSON object, or returns null for anything else. */
function parseObject(text: string): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(text);
    return typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/**
 * Finds the Claude transcript the bridge keeps for a Pi session, or null.
 * Follows pi-claude-bridge 0.13.3 `src/session-store.ts`, which names the
 * state file after the session ID's SHA-256 in UTF-16LE.
 */
function findBridgeTranscript(dirs: SessionDirs, piSessionId: string): string | null {
  const hash = createHash("sha256").update(piSessionId, "utf16le").digest("hex");
  const text = readIfPresent(join(dirs.agentDir, "claude-bridge", "sessions", `s-${hash}.json`));
  const state = text === null ? null : parseObject(text);
  if (typeof state?.ccSessionId !== "string" || typeof state.cwd !== "string") return null;
  return join(dirs.claudeDir, "projects", makeProjectFolderName(state.cwd), `${state.ccSessionId}.jsonl`);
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
