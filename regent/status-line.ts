/**
 * Shows the hub's status row in Pi's footer, such as
 * `opus-5-5 · 08:54 · 2 unread · 3 art`. Every 5 seconds it reads the
 * model, finds the newest hub news line in the session and counts the
 * unread reports in the hub's run folder. The yellow `3 art` is the
 * `/artifacts` count, which artifact-viewer.ts sets under its own key.
 * Start with `registerStatusLine`; `describeStatusLine` and
 * `describeArtifactCount` hold all of the row's text.
 */
import type { ExtensionAPI, ExtensionContext, SessionEntry } from "@earendil-works/pi-coding-agent";
import { readdir } from "node:fs/promises";
import type { HelpSection } from "./help.ts";
import { findHubNextKeep, HUB_NEWS_TYPE, splitPlainHubNext } from "./hub-next.ts";

/** Each refresh lists one folder and scans the session in memory, so it is cheap. */
const REFRESH_MS = 5_000;

/** Pi joins every extension's status, sorted by key, on one footer row. */
const STATUS_KEY = "hub-status";

/**
 * The key of the `/artifacts` count. It starts with `STATUS_KEY`, so it
 * sorts right after it and Pi puts the count at the end of this row.
 */
export const ARTIFACT_STATUS_KEY = `${STATUS_KEY}-artifacts`;

/** An unread report, such as `report-docs-fix.md`. `hub read` renames it to `report-docs-fix.<time>.read`. */
const UNREAD_REPORT = /^report-[^.]+\.md$/;

/** The `/help` legend for the footer status row. */
export const STATUS_HELP: HelpSection[] = [
  {
    title: "Footer status row:",
    rows: [
      { term: "opus-5-5", text: "the model" },
      { term: "08:54", text: "the time of the newest hub news line" },
      { term: "2 unread", text: "reports hub read has not archived" },
      { term: "3 art", text: "artifacts that wait on your review in /artifacts, in yellow" },
      { term: "", text: "no news before the first news; ? unread when the run folder cannot be read. No art count while it is 0." },
    ],
  },
];

/** What the footer row shows. */
export interface StatusFacts {
  /** Pi's model id, such as `claude-opus-5-5`, or undefined when no model is set. */
  modelId: string | undefined;
  /** The newest news time, or null before the first news. */
  newsAt: Date | null;
  /** The unread report count, or null when the run folder could not be read. */
  unread: number | null;
}

/**
 * Sets the footer status row at each session start, then 5 seconds after
 * each refresh ends, and stops at session shutdown. The row changes only
 * when its text does.
 */
export function registerStatusLine(pi: ExtensionAPI): void {
  // Each session start and shutdown bumps `session`, so an older loop stops
  // and never writes to a ctx that Pi has replaced.
  let session = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  pi.on("session_start", (_event, ctx) => {
    session += 1;
    clearTimeout(timer);
    if (!ctx.hasUI) return;
    const mine = session;
    let shown: string | null = null;
    const refresh = async (): Promise<void> => {
      const line = await readStatusLine(ctx).catch((error: unknown) => `status row failed: ${String(error)}`);
      if (mine !== session) return;
      if (line !== shown) ctx.ui.setStatus(STATUS_KEY, line);
      shown = line;
      timer = setTimeout(startRefresh, REFRESH_MS);
    };
    // An unhandled rejection would reach Pi, so a throw ends this loop instead.
    const startRefresh = (): void => void refresh().catch(() => {});
    startRefresh();
  });
  pi.on("session_shutdown", () => {
    session += 1;
    clearTimeout(timer);
  });
}

/**
 * Returns the row, such as `opus-5-5 · 08:54 · 2 unread`. It leaves out
 * the thinking level and the word `updated`, so with a short model name
 * and a clock, the row and a two-digit `/artifacts` count fit a
 * 37-column phone screen. A screen too narrow for it cuts off the end.
 */
export function describeStatusLine(facts: StatusFacts): string {
  const model = facts.modelId === undefined ? "no model" : shortenModelId(facts.modelId);
  const news = facts.newsAt === null ? "no news" : formatClock(facts.newsAt);
  const reports = facts.unread === null ? "? unread" : `${facts.unread} unread`;
  return `${model} · ${news} · ${reports}`;
}

/**
 * Returns the `/artifacts` count that follows the row, such as `· 3 art`,
 * with `paint` applied to `3 art`, as Pi's warning yellow does. Pi joins
 * each status with a space, so the text starts with the separator.
 */
export function describeArtifactCount(count: number, paint: (text: string) => string): string {
  return `· ${paint(`${count} art`)}`;
}

/** Returns the time of the newest hub news line in `entries`, or null when none came. */
export function findLastNewsTime(entries: readonly SessionEntry[]): Date | null {
  for (let at = entries.length - 1; at >= 0; at -= 1) {
    const entry = entries[at];
    if (entry.type === "custom_message" && entry.customType === HUB_NEWS_TYPE) return new Date(entry.timestamp);
  }
  return null;
}

/**
 * Returns the run folder of the kept `hub next`, the DIR of
 * `hub next --run DIR`, else `hubRun`, the pane's `HUB_RUN`. Returns null
 * when neither names one.
 */
export function findRunFolder(command: string | null, hubRun: string | undefined): string | null {
  const words = command === null ? [] : (splitPlainHubNext(command) ?? []);
  for (const [at, word] of words.entries()) {
    if (word === "--run") return words[at + 1] ?? null;
    if (word.startsWith("--run=")) return word.slice("--run=".length);
  }
  return hubRun === undefined || hubRun === "" ? null : hubRun;
}

/** Counts the `report-NAME.md` files in `runFolder`, or returns null when it cannot be listed. */
export async function countUnreadReports(runFolder: string | null): Promise<number | null> {
  if (runFolder === null) return null;
  try {
    const names = await readdir(runFolder);
    return names.filter((name) => UNREAD_REPORT.test(name)).length;
  } catch {
    return null;
  }
}

/** Reads the model, the newest news time and the unread count, and returns the row. */
async function readStatusLine(ctx: ExtensionContext): Promise<string> {
  const newsAt = findLastNewsTime(ctx.sessionManager.getEntries());
  const runFolder = findRunFolder(findHubNextKeep().command, process.env.HUB_RUN);
  const unread = await countUnreadReports(runFolder);
  return describeStatusLine({ modelId: ctx.model?.id, newsAt, unread });
}

/** Returns the model id without its provider, `claude-` and date, such as `opus-5-5`. */
function shortenModelId(id: string): string {
  return id
    .slice(id.lastIndexOf("/") + 1)
    .replace(/^claude-/, "")
    .replace(/-\d{8}$/, "");
}

/** Returns the local time as `08:54`. */
function formatClock(time: Date): string {
  const pad = (value: number): string => String(value).padStart(2, "0");
  return `${pad(time.getHours())}:${pad(time.getMinutes())}`;
}
