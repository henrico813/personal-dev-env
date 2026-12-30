/**
 * The `/qa` approval list. It reads the pending requests from one
 * `hub requests --json` reply, draws one request a line, and hands the
 * terminal to the approval command with the request ID as its only
 * argument. The user types yes or no into that command, and nothing
 * here answers for them. It imports nothing from Pi at run time, so
 * `node --test` runs its tests. Start with `runApprovalCommand`, then
 * `readPendingRequests`, `pressApprovalKey` and `drawApprovalScreen`.
 */
import { type Cut, type Exec, type PendingApproval, readErrorLine } from "./board.ts";
import { wrapWords } from "./help.ts";
import { PHONE_COLUMNS } from "./queue.ts";
import { moveStageSelection } from "./stage-list.ts";

/** Shows a request's full text in a pager, then reads yes or no from the terminal alone. */
const APPROVAL_COMMAND = "pde-pr-approve";

/** The one form of ID the approval command takes, 64 lowercase hex digits. */
const REQUEST_ID = /^[0-9a-f]{64}$/;

/** `hub requests` asks Herdr for the agents and reads each request file. */
const REQUESTS_TIMEOUT_MS = 30_000;

/** Rows of the list, as many as the stage list shows. */
const LIST_ROWS = 3;

/** The widest time left a row holds without moving its summary, such as `3h12m`. */
const TIME_COLUMNS = 5;

const LIST_HINT = "j/k g/G  Enter open  r reread  ?  Esc";
const NOT_AN_ID = "not a request ID; nothing ran";

/** The pending requests in hub's order, or why none were read. */
export interface RequestsRead {
  requests: PendingApproval[];
  /** What the list lacks, such as hub's `requests: 2 files did not parse`. */
  problems: string[];
  error: string | null;
}

/** The `/qa` screen. `pressApprovalKey` moves its selection, and `drawApprovalScreen` draws it. */
export interface ApprovalScreen {
  requests: PendingApproval[];
  selected: number;
  problems: string[];
  /** How the last run of the approval command failed, shown until the next key. */
  note: string | null;
}

/** What a key asks of the screen. `open` carries the ID of the request whose approval command the caller runs. */
export type ApprovalOutcome =
  | { kind: "stay" }
  | { kind: "close" }
  | { kind: "help" }
  | { kind: "reread" }
  | { kind: "open"; id: string };

/** How a run of the approval command ended, the part of `spawnSync`'s result that is read. */
export interface CommandEnd {
  /** The exit code, or null when a signal ended the command. */
  status: number | null;
  /** Set when the command could not start, such as when it is not installed. */
  error?: Error;
}

/** The terminal `runApprovalCommand` gives away and takes back, passed in so tests can fake it. */
export interface ApprovalTerminal {
  /** Gives the terminal up, as Pi's `tui.stop` does. */
  stop(): void;
  /** Takes the terminal back, as Pi's `tui.start` does. */
  start(): void;
  /** Runs a command on the terminal and waits for its end, as `spawnSync` does. */
  spawn(command: string, args: string[], options: { stdio: "inherit" }): CommandEnd;
}

/**
 * Runs `pde-pr-approve ID` on the terminal, between `stop` and `start`,
 * and returns null after exit 0, else the line to show, such as
 * `pde-pr-approve exited 1`. The ID is the only argument and no shell
 * reads it. Regent pipes nothing in, so it has no way to answer for
 * the user. Run it inside `ignoreInterruptsDuring`, or Ctrl-C at the
 * command ends Pi too. An `id` that is not a request ID runs nothing
 * and leaves the terminal alone.
 */
export function runApprovalCommand(id: string, terminal: ApprovalTerminal): string | null {
  if (!isRequestId(id)) return NOT_AN_ID;
  terminal.stop();
  try {
    const end = terminal.spawn(APPROVAL_COMMAND, [id], { stdio: "inherit" });
    if (end.error !== undefined) return `${APPROVAL_COMMAND} did not start: ${end.error.message}`;
    if (end.status === 0) return null;
    return `${APPROVAL_COMMAND} exited ${end.status ?? "on a signal"}`;
  } finally {
    // Pi must get its terminal back even when `spawn` throws, or the chat stays dead.
    terminal.start();
  }
}

/**
 * Runs `work` and holds a SIGINT listener until it ends. Out of raw
 * mode, Ctrl-C at the approval command signals Pi too, and Node handles
 * that signal on a later loop turn, after `spawnSync` returns. Pi's
 * signal-exit listener ends Pi when it is the only listener then, so
 * `work` must reach a later loop turn after each run, as `/qa` does
 * with its next hub read.
 */
export async function ignoreInterruptsDuring<T>(work: () => Promise<T>): Promise<T> {
  process.on("SIGINT", ignoreInterrupt);
  try {
    return await work();
  } finally {
    process.off("SIGINT", ignoreInterrupt);
  }
}

/** Listening is enough to keep Pi alive on Ctrl-C. */
function ignoreInterrupt(): void {}

/** Returns true only for 64 lowercase hex digits, so a flag, a space or a path never passes. */
export function isRequestId(id: string): boolean {
  return REQUEST_ID.test(id);
}

/**
 * Reads the pending requests from one `hub requests --json` reply, in
 * hub's order, newest change first. A failed or malformed reply gives
 * no requests and the reason, so it never reads as nothing pending. A
 * pending row whose ID is not a request ID is left out and counted in
 * a problem line.
 */
export async function readPendingRequests(exec: Exec): Promise<RequestsRead> {
  const run = await exec("hub", ["requests", "--json"], { timeout: REQUESTS_TIMEOUT_MS });
  if (run.killed) return { requests: [], problems: [], error: "timed out" };
  if (run.code !== 0) return { requests: [], problems: [], error: readErrorLine(run.stderr) ?? `exit ${run.code}` };
  const reply = parseRequestsReply(run.stdout);
  if (reply === null) return { requests: [], problems: [], error: "bad reply: no request list" };
  const pending = reply.rows.filter((row) => row.state === "pending");
  const requests = pending.map(readRequest).filter((request) => isRequestId(request.id));
  const leftOut = pending.length - requests.length;
  const problems = leftOut > 0 ? [...reply.problems, `left out ${leftOut} with no request ID`] : reply.problems;
  return { requests, problems, error: null };
}

/** Returns a new `/qa` screen with the first request selected. `note` is how the last run of the approval command failed, or null. */
export function makeApprovalScreen(read: RequestsRead, note: string | null): ApprovalScreen {
  return { requests: read.requests, selected: 0, problems: read.problems, note };
}

/**
 * Acts on one key of `/qa`, named `enter`, `escape` or its character.
 * It clears the note, then moves the selection or says what the key
 * asks. The caller closes the screen, reads again or hands the
 * terminal over.
 */
export function pressApprovalKey(screen: ApprovalScreen, key: string): ApprovalOutcome {
  screen.note = null;
  if (key === "escape") return { kind: "close" };
  if (key === "?") return { kind: "help" };
  if (key === "r") return { kind: "reread" };
  if (key === "enter") {
    const request = screen.requests[screen.selected];
    return request === undefined ? { kind: "stay" } : { kind: "open", id: request.id };
  }
  screen.selected = moveStageSelection(screen.selected, key, screen.requests.length);
  return { kind: "stay" };
}

/**
 * Returns the screen's lines, none wider than `width` or 40 columns,
 * whichever is less. The heading is first and the key hint last. A
 * summary is cut, and a problem or a note wraps at spaces so the user
 * reads all of it.
 */
export function drawApprovalScreen(screen: ApprovalScreen, width: number, cut: Cut): string[] {
  const columns = Math.min(width, PHONE_COLUMNS);
  const notes = [...screen.problems, ...(screen.note === null ? [] : [screen.note])].flatMap((line) => wrapWords(line, columns, ""));
  const request = screen.requests[screen.selected];
  if (request === undefined) return [cut("no pending requests", columns), ...notes, cut("r reread  Esc close", columns)];
  const lastStart = Math.max(screen.requests.length - LIST_ROWS, 0);
  const first = Math.min(Math.max(screen.selected - 1, 0), lastStart);
  const rows = screen.requests
    .slice(first, first + LIST_ROWS)
    .map((row, place) => cut(drawRequestRow(row, first + place === screen.selected), columns));
  const heading = cut(`Approvals ${screen.selected + 1} of ${screen.requests.length}`, columns);
  const filedBy = request.session === null ? "no live session" : `from ${request.session}`;
  return [heading, ...rows, cut(`${request.ref} ${filedBy}`, columns), ...notes, cut(LIST_HINT, columns)];
}

/** Returns one list row, such as `> 3h12m demo #358 merge` for the selected request. */
function drawRequestRow(request: PendingApproval, isSelected: boolean): string {
  const timeLeft = (request.time_left ?? "-").padEnd(TIME_COLUMNS);
  return `${isSelected ? ">" : " "} ${timeLeft} ${request.summary.replace(/\s+/g, " ").trim()}`;
}

/** Returns the rows and problem lines of a `hub requests --json` reply, or null when `stdout` holds no request list. */
function parseRequestsReply(stdout: string): { rows: Record<string, unknown>[]; problems: string[] } | null {
  let reply: unknown;
  try {
    reply = JSON.parse(stdout);
  } catch {
    return null;
  }
  const fields = readFields(reply);
  if (fields === null) return null;
  const listed = fields.requests;
  if (!Array.isArray(listed)) return null;
  const rows = listed.flatMap((row: unknown) => {
    const fields = readFields(row);
    return fields === null ? [] : [fields];
  });
  const noted: unknown[] = Array.isArray(fields.problems) ? fields.problems : [];
  return { rows, problems: noted.filter((line) => typeof line === "string") };
}

/** Returns the request of one row, with an empty ID when the row holds no text for it. */
function readRequest(row: Record<string, unknown>): PendingApproval {
  const id = readText(row.id) ?? "";
  return {
    id,
    ref: readText(row.ref) ?? `A${id.slice(0, 6)}`,
    summary: readText(row.summary) ?? "-",
    session: readText(row.session),
    time_left: readText(row.time_left),
  };
}

/** Returns the fields of a JSON object or list, or null for any other value. */
function readFields(value: unknown): Record<string, unknown> | null {
  const isObject = typeof value === "object" && value !== null;
  return isObject ? { ...value } : null;
}

/** Returns a field's text, or null when it holds none. */
function readText(value: unknown): string | null {
  return typeof value === "string" ? value : null;
}
