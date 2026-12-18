/**
 * Runs the hub's `hub next` as a child process, so the hub's turn ends while
 * it waits and the child's line starts the next turn. The bash tool hands
 * each call that runs `hub next` to `keepHubNext`, which refuses one that is
 * not plain; read it, `handleHubNextExit` and `registerHubNext` first.
 */
import type { AgentToolResult, ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import type { ChildProcess } from "node:child_process";
import { spawn } from "node:child_process";
import { maskText } from "./secret-masking.ts";

/**
 * The kept command and its child processes. One object per Pi process lives
 * on `globalThis`, so it outlives the extension copy Pi replaces on `/reload`,
 * `/new`, `/resume` and `/fork`.
 */
export interface HubNextKeep {
  /** The last plain `hub next` the model ran, or null once another hub took the run. */
  command: string | null;
  /** Every child still running. Only `newest` may be restarted. */
  children: Set<ChildProcess>;
  newest: ChildProcess | null;
  /** Lines no live copy could send yet. */
  pending: string[];
  /** The live copy's sender, or null between `session_shutdown` and `session_start`. */
  deliver: ((line: string) => void) | null;
  compacting: boolean;
  restartTimes: number[];
  /** The session file the newest child was started with; a restart uses it. */
  sessionFile: string | null;
}

/**
 * What a child printed before it ended, or why it never started. An empty
 * exit keeps the last line `hub` wrote to stderr as its reason.
 */
export type HubNextExit =
  | { kind: "line"; content: string }
  | { kind: "replaced" }
  | { kind: "empty"; reason?: string }
  | { kind: "not-started"; reason: string };

/** The custom message type of a news line, which `index.ts` draws. */
export const HUB_NEWS_TYPE = "hub-news";

const KEEP_KEY = Symbol.for("regent.hub-next");
const STARTED = "hub next runs in the background; its line will start your next turn";
const RUN_ALONE = "run hub next alone, with no other command on the line";
const WRITE_OUT = 'write the run folder out in full, such as hub next --run "/srv/hub/herdr-hub.Ab12"';
// The first line `hub next` prints when a newer `hub next` claims the run.
const REPLACED = "replaced by a newer hub next";
const RESTART_LIMIT = 3;
const RESTART_WINDOW_MS = 60_000;
const IDLE_CHECK_MS = 250;
// These reasons change the session file, so the kept command starts again with the new one.
const SWITCH_REASONS = new Set(["new", "resume", "fork"]);
// A bare word, or a quoted part, such as --run="/srv/hub/run folder".
const WORD = /(?:[\w./:=,@%+-]|'[^']*'|"[^"]*")+/g;

/** Returns the keep of this Pi process, and makes it on the first call. */
export function findHubNextKeep(): HubNextKeep {
  const store = globalThis as unknown as Record<symbol, HubNextKeep | undefined>;
  store[KEEP_KEY] ??= {
    command: null,
    children: new Set(),
    newest: null,
    pending: [],
    deliver: null,
    compacting: false,
    restartTimes: [],
    sessionFile: null,
  };
  return store[KEEP_KEY];
}

/**
 * Splits a command that is only `hub next` and its options into words, or
 * returns null. A `$`, `~`, backtick, `*` or backslash makes it not plain,
 * since regent runs it with no shell.
 */
export function splitPlainHubNext(command: string): string[] | null {
  if (/[$~`*\\]/.test(command)) return null;
  // Anything left between the words, such as `&&`, `;` or `>`, is more shell.
  if (command.replace(WORD, " ").trim() !== "") return null;
  const words = (command.match(WORD) ?? []).map((word) => word.replace(/'([^']*)'|"([^"]*)"/g, "$1$2"));
  if (words[0] !== "hub" || words[1] !== "next") return null;
  return hasOnlyHubNextOptions(words.slice(2)) ? words : null;
}

/**
 * Finds `hub next` where the shell would run it, such as after `&&` or `;`.
 * Quoted text, a heredoc body and a later word, as in `card note X hub next`,
 * are skipped, so those calls still run in bash.
 */
export function runsHubNext(command: string): boolean {
  const unquoted = command.replace(/'[^']*'|"(?:[^"\\]|\\.)*"/g, " ");
  // Everything from `<<` on is cut, since a heredoc body is text.
  const commandText = unquoted.split("<<")[0];
  return /(?:^|[;&|(\n])\s*hub\s+next(?![\w-])/.test(commandText);
}

/**
 * Takes over a plain `hub next` call and returns its immediate tool result.
 * Throws the refusal for any other call that runs `hub next`, which Pi shows
 * the model as a failed bash call.
 */
export function keepHubNext(
  command: string,
  keep: HubNextKeep,
  sessionFile: string | null,
): AgentToolResult<unknown> {
  if (splitPlainHubNext(command) === null) {
    const plainOnceWrittenOut = splitPlainHubNext(command.replace(/[$~`*\\]/g, "x")) !== null;
    throw new Error(plainOnceWrittenOut ? WRITE_OUT : RUN_ALONE);
  }
  keep.command = command;
  // The model's own call is a fresh start, so earlier restarts no longer count.
  keep.restartTimes = [];
  startHubNext(keep, sessionFile);
  return { content: [{ type: "text", text: STARTED }], details: undefined };
}

/**
 * Starts the kept command as a new child with this session file. An older
 * child is never stopped here; `hub` ends it once the new one claims the run.
 */
export function startHubNext(keep: HubNextKeep, sessionFile: string | null): void {
  const words = keep.command === null ? null : splitPlainHubNext(keep.command);
  if (words === null) return;
  keep.sessionFile = sessionFile;
  // No shell, so `setpriv` execs `hub` and `hub` itself gets TERM when Pi dies.
  const child = spawn("setpriv", ["--pdeathsig", "TERM", ...words], {
    // Node leaves out a variable whose value is undefined.
    env: { ...process.env, PI_SESSION_FILE: sessionFile ?? undefined },
    stdio: ["ignore", "pipe", "pipe"],
  });
  keep.children.add(child);
  keep.newest = child;
  let output = "";
  let errors = "";
  child.stdout?.setEncoding("utf8").on("data", (text: string) => {
    output += text;
  });
  child.stderr?.setEncoding("utf8").on("data", (text: string) => {
    errors += text;
  });
  child.on("error", (error) => handleHubNextExit(keep, child, { kind: "not-started", reason: error.message }));
  child.on("close", () => handleHubNextExit(keep, child, readHubNextOutput(output, errors)));
}

/** Stops every child. Only for `session_shutdown` with the reason `quit`. */
export function stopHubNext(keep: HubNextKeep): void {
  const children = [...keep.children];
  // Emptied first, so the stopped children's ends restart nothing.
  keep.children.clear();
  keep.newest = null;
  for (const child of children) child.kill("SIGTERM");
}

/**
 * Decides what a child's end means. It sends the line, drops it, restarts the
 * child, or forgets the kept command.
 */
export function handleHubNextExit(keep: HubNextKeep, child: ChildProcess, exit: HubNextExit): void {
  // Node emits both `error` and `close` for a child that never started, and a
  // child `stopHubNext` let go has nothing left to tell.
  if (!keep.children.delete(child)) return;
  const isNewest = keep.newest === child;
  if (isNewest) keep.newest = null;
  if (exit.kind === "line") return sendLine(keep, exit.content);
  // An older child ends because this keep started a newer one.
  if (!isNewest) return;
  if (exit.kind === "replaced") {
    // Another hub took the run, so a later `/new` must not take it back.
    keep.command = null;
    return sendLine(keep, REPLACED);
  }
  restartOrGiveUp(keep, exit.reason ?? null);
}

/** Hooks this extension copy's session events to the keep, so news goes through the live copy. */
export function registerHubNext(pi: ExtensionAPI): void {
  const keep = findHubNextKeep();
  let idleCheck: ReturnType<typeof setInterval> | undefined;
  const sendPendingWhenIdle = (ctx: ExtensionContext): void => {
    clearInterval(idleCheck);
    idleCheck = setInterval(() => {
      if (!ctx.isIdle()) return;
      clearInterval(idleCheck);
      sendPending(keep);
    }, IDLE_CHECK_MS);
  };
  // Esc, `/new`, `/resume` and `/fork` drop a line Pi queued during a turn,
  // so news only ever starts a turn in an idle Pi.
  const sendOrHold = (line: string, ctx: ExtensionContext): void => {
    if (keep.compacting || !ctx.isIdle()) {
      keep.pending.push(line);
      // The end of a compaction starts its own idle check.
      if (!keep.compacting) sendPendingWhenIdle(ctx);
      return;
    }
    if (!sendHubNews(pi, line)) keep.pending.push(line);
  };
  pi.on("session_start", (event, ctx) => {
    // A switch during a compaction gets no `session_compact` in this copy.
    keep.compacting = false;
    keep.deliver = (line) => sendOrHold(line, ctx);
    sendPending(keep);
    if (keep.command !== null && SWITCH_REASONS.has(event.reason)) {
      startHubNext(keep, ctx.sessionManager.getSessionFile() ?? null);
    }
  });
  pi.on("session_before_compact", () => {
    keep.compacting = true;
  });
  // Pi still reports itself busy at `session_compact`, so the idle check sends the held lines.
  const releaseWhenIdle = (_event: unknown, ctx: ExtensionContext): void => {
    keep.compacting = false;
    sendPendingWhenIdle(ctx);
  };
  pi.on("session_compact", releaseWhenIdle);
  pi.on("session_compact_failed", releaseWhenIdle);
  pi.on("session_shutdown", (event) => {
    clearInterval(idleCheck);
    keep.deliver = null;
    // On other reasons a new copy takes over the same children.
    if (event.reason === "quit") stopHubNext(keep);
  });
}

/**
 * Sends a masked news line that starts Pi's next turn. Returns false, having
 * sent nothing, when Pi has replaced this copy.
 */
export function sendHubNews(pi: ExtensionAPI, content: string): boolean {
  const masked = maskText(content);
  try {
    pi.sendMessage(
      { customType: HUB_NEWS_TYPE, content: masked, display: true },
      { triggerTurn: true, deliverAs: "followUp" },
    );
  } catch {
    // A copy Pi has replaced throws here; the next copy sends the line.
    return false;
  }
  return true;
}

function hasOnlyHubNextOptions(options: string[]): boolean {
  let at = 0;
  while (at < options.length) {
    const option = options[at];
    if (option === "--json" || option === "--start-reviews" || /^--(?:run|timeout)=./.test(option)) at += 1;
    else if ((option === "--run" || option === "--timeout") && at + 1 < options.length) at += 2;
    else return false;
  }
  return true;
}

// `hub` adds a second line about its pane to some news lines; the news is all of it.
function readHubNextOutput(output: string, errors: string): HubNextExit {
  const text = output.trim();
  if (text === "") return { kind: "empty", reason: errors.trim().split("\n").at(-1) || undefined };
  if (text.split("\n")[0] === REPLACED) return { kind: "replaced" };
  return { kind: "line", content: text };
}

function restartOrGiveUp(keep: HubNextKeep, reason: string | null): void {
  const now = Date.now();
  keep.restartTimes = keep.restartTimes.filter((time) => now - time < RESTART_WINDOW_MS);
  if (keep.restartTimes.length < RESTART_LIMIT) {
    keep.restartTimes.push(now);
    startHubNext(keep, keep.sessionFile);
    return;
  }
  const detail = reason === null ? "" : ` (${reason})`;
  sendLine(
    keep,
    `hub next stopped with no news after ${RESTART_LIMIT} restarts in a minute${detail}; check hub status, then run hub next again`,
  );
}

function sendLine(keep: HubNextKeep, line: string): void {
  if (keep.deliver === null) keep.pending.push(line);
  else keep.deliver(line);
}

function sendPending(keep: HubNextKeep): void {
  for (const line of keep.pending.splice(0)) sendLine(keep, line);
}
