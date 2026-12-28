/**
 * The `/qu` queue, everything that waits on the user in one list. It
 * holds the approval requests that wait, each in-review card's next
 * step, how many card questions wait, and the sessions that wait in
 * their tabs. It imports nothing from Pi at run time, so `node --test`
 * runs its tests. Start with `readQueue`.
 */
import { type Cut, type Exec, type ExecResult, readErrorLine } from "./board.ts";

/** The widest line `/qu` draws, a phone's width. */
export const QUEUE_COLUMNS = 40;

/** Each `hub` or `card` read takes well under a second; this allows for a slow vault. */
const READ_TIMEOUT_MS = 30_000;

/**
 * Reads the approvals and in-review cards, and returns the queue's
 * lines, uncut, ending with the lines the caller passes. Those are the
 * line `describeQuestionCount` gives, then the lines
 * `describeWaitingSessions` gives. A failed read gives a line that says
 * why, and the other parts still show.
 */
export async function readQueue(exec: Exec, waits: string[]): Promise<string[]> {
  const [approvals, reviews] = await Promise.all([readApprovals(exec), readReviews(exec)]);
  return [...approvals, ...reviews, ...waits];
}

/** Cuts each line to `width` or 40 columns, whichever is less, so none wraps. */
export function drawQueue(lines: string[], width: number, cut: Cut): string[] {
  const columns = Math.min(width, QUEUE_COLUMNS);
  return lines.map((line) => cut(line, columns));
}

/** Returns the pending requests of `hub requests --json`, such as `  A1c57b6 merge #358, owner/demo`. */
async function readApprovals(exec: Exec): Promise<string[]> {
  const reply = parseReply(await exec("hub", ["requests", "--json"], { timeout: READ_TIMEOUT_MS }));
  const requests: unknown = reply.ok && isRecord(reply.value) ? reply.value.requests : undefined;
  if (!Array.isArray(requests)) return [`approvals not read: ${reply.ok ? "no requests list" : reply.reason}`];
  const pending = requests.flatMap(describePendingRequest);
  return [`approvals: ${pending.length}`, ...pending];
}

/** Returns the line of a request that waits on the user, or no line for any other entry. */
function describePendingRequest(request: unknown): string[] {
  if (!isRecord(request)) return [];
  if (request.state !== "pending") return [];
  return [`  ${String(request.ref)} ${String(request.summary)}`];
}

/** Returns each in-review card with its next step, such as `  DEMO-12 review PR #498`. */
async function readReviews(exec: Exec): Promise<string[]> {
  const listed = parseReply(await exec("card", ["list", "--stage", "in-review", "--json"], { timeout: READ_TIMEOUT_MS }));
  if (!listed.ok || !Array.isArray(listed.value)) {
    return [`reviews not read: ${listed.ok ? "no card list" : listed.reason}`];
  }
  const keys = listed.value.flatMap((card) => (isRecord(card) && typeof card.key === "string" ? [card.key] : []));
  const steps = await Promise.all(keys.map((key) => readNextStep(exec, key)));
  return [`in review: ${keys.length}`, ...keys.map((key, place) => `  ${key} ${steps[place]}`)];
}

/** Returns the card's newest `next:` step, `no next step`, or why the card was not read. */
export async function readNextStep(exec: Exec, key: string): Promise<string> {
  const shown = parseReply(await exec("card", ["show", key, "--json"], { timeout: READ_TIMEOUT_MS }));
  if (!shown.ok) return `not read: ${shown.reason}`;
  const sections = isRecord(shown.value) ? shown.value.sections : undefined;
  const log = isRecord(sections) && typeof sections.Log === "string" ? sections.Log : "";
  return findNextStep(log) ?? "no next step";
}

/**
 * Returns the step of the Log's newest `next: ` line, as hub does. A
 * `card note` line reads `- 2026-11-11 note (hub): next: review PR #498`.
 */
function findNextStep(log: string): string | null {
  let step: string | null = null;
  for (const line of log.split("\n")) {
    const words = line.startsWith("- ") ? line.slice(2).split(" ").slice(1).join(" ") : "";
    const at = words.indexOf("): ");
    const text = at === -1 ? words : words.slice(at + 3);
    if (text.startsWith("next: ")) step = text.slice(6).trim();
  }
  return step;
}

/** A run's JSON, or why it gave none, such as `no default vault`. */
export type Reply = { ok: true; value: unknown } | { ok: false; reason: string };

/** Parses a run's output as JSON. */
export function parseReply(run: ExecResult): Reply {
  if (run.killed) return { ok: false, reason: "timed out" };
  if (run.code !== 0) return { ok: false, reason: readErrorLine(run.stderr) ?? `exit ${run.code}` };
  try {
    return { ok: true, value: JSON.parse(run.stdout) };
  } catch {
    return { ok: false, reason: "not JSON" };
  }
}

/** Returns whether `value` is a plain object whose fields can be read. */
export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
