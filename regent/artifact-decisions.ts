/**
 * Keeps the user's approvals and rejections of artifact files in a JSON
 * file, so a decided file stays out of `/artifacts` after the host restarts. A
 * decision belongs to the file, not to the session whose row the user
 * picked, so it hides every row of that file. Start with
 * `openDecisionStore`.
 */
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import type { Decision, SavedDecision } from "./artifacts.ts";

/** Counts writes in this process, so two stores, as before and after a reload, never share a temporary file. */
let writeCount = 0;

/** The saved decisions, and the one way to add one. */
export interface DecisionStore {
  /** Returns the saved decision on a file's path, or undefined. */
  find(path: string): SavedDecision | undefined;
  /** Reads the file again, so decisions another hub saved since show here too. */
  reload(): Promise<void>;
  /**
   * Keeps a decision with the time now and `modified`, the row's newest
   * change as `findNewestChange` reads it, or null when none could be
   * read. Then it reads the file again, so another hub's decisions are
   * kept, and writes every decision to it. Returns why the write failed,
   * or null. A failed write still keeps the decision until the host
   * restarts.
   */
  record(path: string, decision: Decision, modified: number | null): Promise<string | null>;
}

/** Returns the decisions file under the state folder, such as `~/.local/state/pde/regent/artifact-decisions.json`. */
export function findDecisionFile(stateHome: string): string {
  return join(stateHome, "pde", "regent", "artifact-decisions.json");
}

/**
 * Reads the decisions file into a store. A missing or broken file gives
 * an empty store, and the next decision writes a new file over it. A
 * file that exists but cannot be read is never written over, so its
 * decisions are not lost. Each new decision then lasts only until the
 * host restarts, and `record` returns why.
 */
export async function openDecisionStore(file: string, now: () => number = Date.now): Promise<DecisionStore> {
  let read = await readDecisionText(file);
  const saved = parseDecisions(read.text);
  // Reads the file and keeps the newer decision on each path, so a decision another hub saved is not lost.
  const mergeFile = async (): Promise<void> => {
    read = await readDecisionText(file);
    for (const [path, entry] of parseDecisions(read.text)) {
      const mine = saved.get(path);
      if (mine === undefined || entry.at > mine.at) saved.set(path, entry);
    }
  };
  // Each write waits for the one before it, so an older map never lands last.
  let writing: Promise<string | null> = Promise.resolve(null);
  return {
    find: (path) => saved.get(path),
    reload: () => {
      writing = writing.then(async () => {
        await mergeFile();
        return null;
      });
      return writing.then(() => {});
    },
    async record(path, decision, modified) {
      saved.set(path, { decision, at: now(), modified });
      writing = writing.then(async () => {
        await mergeFile();
        return read.failure ?? (await writeDecisions(file, saved));
      });
      return writing;
    },
  };
}

/** Returns the file's text, "" for a missing file, or why a file that exists could not be read. */
async function readDecisionText(file: string): Promise<{ text: string; failure: string | null }> {
  try {
    return { text: await readFile(file, "utf8"), failure: null };
  } catch (error) {
    const code = isRecord(error) ? error["code"] : undefined;
    const isMissing = code === "ENOENT";
    return { text: "", failure: isMissing ? null : `cannot read the saved decisions: ${String(error)}` };
  }
}

/** Reads the file's text into a map by path. Entries of the wrong shape are dropped. */
function parseDecisions(text: string): Map<string, SavedDecision> {
  const saved = new Map<string, SavedDecision>();
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return saved;
  }
  const decisions = isRecord(parsed) ? parsed["decisions"] : undefined;
  if (!isRecord(decisions)) return saved;
  for (const [path, entry] of Object.entries(decisions)) {
    if (isSavedDecision(entry)) saved.set(path, entry);
  }
  return saved;
}

/**
 * Writes every decision to a new file beside `file`, then renames it over
 * `file`, so a write cut short never leaves a broken file. Returns why
 * it failed, or null.
 */
async function writeDecisions(file: string, saved: Map<string, SavedDecision>): Promise<string | null> {
  writeCount += 1;
  const next = join(dirname(file), `.artifact-decisions.${process.pid}.${writeCount}.json`);
  try {
    await mkdir(dirname(file), { recursive: true });
    await writeFile(next, `${JSON.stringify({ decisions: Object.fromEntries(saved) }, null, 2)}\n`);
    await rename(next, file);
    return null;
  } catch (error) {
    await rm(next, { force: true }).catch(() => {});
    return `cannot save the decision: ${String(error)}`;
  }
}

/** Reports whether a parsed value is a saved decision. */
function isSavedDecision(value: unknown): value is SavedDecision {
  if (!isRecord(value)) return false;
  const isDecision = value["decision"] === "approved" || value["decision"] === "rejected";
  const hasTime = typeof value["at"] === "number";
  const hasModified = typeof value["modified"] === "number" || value["modified"] === null;
  return isDecision && hasTime && hasModified;
}

/** Reports whether a value is a plain object, so its fields can be read. */
function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
