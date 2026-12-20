/**
 * Shows the hub's status row in Pi's footer, such as
 * `opus-5-5 med · 08:54 · 2 unread`. Every 5 seconds it reads the model
 * and thinking level, finds the newest hub news line in the session and
 * counts the unread reports in the hub's run folder. Start with
 * `registerStatusLine`; `describeStatusLine` holds all of the row's text.
 */
import type { ExtensionAPI, ExtensionContext, SessionEntry } from "@earendil-works/pi-coding-agent";
import { readdir } from "node:fs/promises";
import type { HelpSection } from "./help.ts";
import { findHubNextKeep, HUB_NEWS_TYPE, splitPlainHubNext } from "./hub-next.ts";

/** Each refresh lists one folder and scans the session in memory, so it is cheap. */
const REFRESH_MS = 5_000;

/** Pi joins every extension's status, sorted by key, on one footer row. */
const STATUS_KEY = "hub-status";

/** An unread report, such as `report-docs-fix.md`. `hub read` renames it to `report-docs-fix.<time>.read`. */
const UNREAD_REPORT = /^report-[^.]+\.md$/;

/** The phone's hub screen is 40 columns wide. */
const ROW_COLUMNS = 40;

/** Short words for Pi's thinking levels. A level not listed shows as it is. */
const SHORT_LEVELS: Record<string, string> = { minimal: "min", medium: "med" };

/** The `/help` legend for the footer status row. */
export const STATUS_HELP: HelpSection[] = [
  {
    title: "Footer status row:",
    rows: [
      { term: "opus-5-5 med", text: "the model and its thinking level" },
      { term: "08:54", text: "the newest hub news line" },
      { term: "2 unread", text: "reports hub read has not archived" },
      { term: "", text: "no news before the first news; ? unread when the run folder cannot be read." },
    ],
  },
];

/** What the footer row shows. */
export interface StatusFacts {
  /** Pi's model id, such as `claude-opus-5-5`, or undefined when no model is set. */
  modelId: string | undefined;
  /** Pi's thinking level, such as `medium`. */
  thinkingLevel: string | undefined;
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
 * Returns the row, such as `opus-5-5 med · 08:54 · 2 unread`, within 40
 * columns. A long model name is cut to fit, so the time and count always show.
 */
export function describeStatusLine(facts: StatusFacts): string {
  const news = facts.newsAt === null ? "no news" : formatClock(facts.newsAt);
  const reports = facts.unread === null ? "? unread" : `${facts.unread} unread`;
  const rest = ` · ${news} · ${reports}`;
  const level = facts.thinkingLevel === undefined ? "" : ` ${SHORT_LEVELS[facts.thinkingLevel] ?? facts.thinkingLevel}`;
  let model = facts.modelId === undefined ? "no model" : shortenModelId(facts.modelId);
  const room = ROW_COLUMNS - rest.length - level.length;
  if (model.length > room) model = `${model.slice(0, Math.max(room - 1, 0))}~`;
  return `${model}${level}${rest}`;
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
  return describeStatusLine({ modelId: ctx.model?.id, thinkingLevel: ctx.thinkingLevel, newsAt, unread });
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
