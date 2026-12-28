/**
 * Reads the board with `hub board --json` in the background and draws
 * the six-row board strip from the last good read. It writes nothing
 * to disk. It imports nothing from Pi at run time, so `node --test`
 * runs its tests. Start with `readBoard` and `drawStrip`.
 */
import type { ColorKind } from "./colors.ts";

/** One choice of a waiting question, from a line such as `- A: keep them`. */
export interface Choice { label: string; text: string }

/** One waiting question, as `hub board --json` gives it. */
export interface Question {
  key: string;
  card_title: string;
  /** The card's own number, `1` for `Q1`. Used in `hub answer`, never shown. */
  card_number: number;
  title: string;
  text: string[];
  choices: Choice[];
  /** A choice's label, or null when the `Recommended:` line names none. */
  recommended: string | null;
  recommended_why: string;
  if_no_reply: string | null;
  /** Such as `2026-12-03`, or null for a hand-typed item. */
  asked_on: string | null;
}

/** One session that waits in its own tab, such as `docs-fix` with why `blocked`. */
export interface WaitingSession { name: string; why: string }

/** One card with its state. `next` and `readiness` are the hub's words, such as `fix_ci`. */
export interface CardRow {
  key: string;
  project: string;
  title: string;
  /** `card`'s word for the stage, such as `in-review`. */
  stage: string;
  readiness: string;
  waiting_on: string | null;
  next: string;
  /** Such as `PR #336 fails`. */
  next_detail: string | null;
  /** True when the next step is the user's to do. */
  needs_owner: boolean;
  work_summary: string | null;
}

/** A stage's count and limit. `limit` is null when `card board` failed. */
export interface StageCount { count: number; limit: number | null }

/** One card's newest event, such as `DEMO-118 Faster search: report`. */
export interface BoardEvent { time: string; text: string }

/** The whole reply of `hub board --json`. */
export interface Board {
  read_at: string;
  questions: Question[];
  /** The sessions that are blocked or marked "needs you", by name. */
  waiting_sessions: WaitingSession[];
  active: StageCount & { working: number };
  in_review: StageCount & { failing: number };
  events: BoardEvent[];
  /** Fault rows, then failed reads, such as `questions: card: no default vault`. */
  problems: string[];
  /**
   * When `hub away` started, such as `2026-12-14T17:51:00+00:00`, or
   * null while the user is here. A `hub` older than the field leaves it out.
   */
  away_since?: string | null;
}

/** Names one question across reads by its card key and card number. */
export type QuestionId = `${string} Q${number}`;

/** What one `pi.exec` run gives. */
export interface ExecResult { stdout: string; stderr: string; code: number; killed: boolean }

/**
 * `pi.exec`, passed in so tests can fake it. A program that cannot start
 * gives code 1, and a run killed at its timeout gives `killed` true.
 * `pi.exec` throws once Pi has torn the extension down, so answer-path.ts
 * turns a throw into code 1 too.
 */
export type Exec = (command: string, args: string[], options?: { timeout?: number }) => Promise<ExecResult>;

/** What a hub call did, as the line to show, whether it worked, and whether the board must be read again. */
export interface ActResult { ok: boolean; line: string; reread: boolean }

/** The extension's memory between reads. */
export interface BoardState {
  /** The last good read, or null before the first one. */
  last: Board | null;
  /** Why the newest read failed, or null after a good one. */
  error: string | null;
  /** True while `hub board --json` runs. */
  running: boolean;
  /** True when a read was asked for while one ran. */
  again: boolean;
  /** True after the session ends, so no read starts or redraws. */
  stopped: boolean;
  /** Questions saved in this session, with the save time in ms. */
  hidden: Map<QuestionId, number>;
  /** The open `/q` screen, which redraws from each new read, or null. */
  screen: { refresh(): void } | null;
  /** Called after each good or failed read. */
  onRead: (state: BoardState) => void;
  /** The clock, in ms. Tests pass their own. */
  now: () => number;
}

/** What one call of `readBoard` did. */
export type ReadResult = { kind: "read"; board: Board } | { kind: "failed"; reason: string } | { kind: "queued" };

/** Paints text in one of hub board's colors. Tests pass `(_kind, text) => text`. */
export type Paint = (kind: ColorKind, text: string) => string;

/**
 * Cuts text to a number of columns with `~` in the last one. index.ts
 * passes pi-tui's `truncateToWidth`, which skips color codes.
 */
export type Cut = (text: string, width: number) => string;

/** Reads took up to 63 s; this allows about three times that. */
const READ_TIMEOUT_MS = 180_000;

/** A sidebar write is one Herdr call; this leaves room for a slow one. */
const COUNT_TIMEOUT_MS = 30_000;

/** At this width and wider, the strip uses the board's own words. */
const WIDE_COLUMNS = 80;

/** The strip's event rows; `hub board --json` gives up to five events. */
const EVENT_ROWS = 4;

/** The start of the `problems` line that says `card` failed. */
const QUESTIONS_PROBLEM = "questions:";

/** The fields `parseBoard` checks, with the kind each must be. */
const REQUIRED_FIELDS = {
  read_at: "string", questions: "array", waiting_sessions: "array", active: "object",
  in_review: "object", events: "array", problems: "array",
} as const;

/** Makes an empty state. */
export function makeBoardState(onRead: (state: BoardState) => void, now = Date.now): BoardState {
  const flags = { running: false, again: false, stopped: false };
  return { last: null, error: null, ...flags, hidden: new Map(), screen: null, onRead, now };
}

/**
 * Runs `hub board --json` once and keeps its reply as the last good
 * read. When a read is already running, it asks that read to start one
 * more when it ends, and returns `queued`. A failed run keeps the last
 * good read and sets `state.error`.
 */
export async function readBoard(exec: Exec, state: BoardState): Promise<ReadResult> {
  if (state.running) {
    state.again = true;
    return { kind: "queued" };
  }
  state.running = true;
  let result: ReadResult;
  try {
    const startedAt = state.now();
    const run = await exec("hub", ["board", "--json"], { timeout: READ_TIMEOUT_MS });
    result = takeReply(state, run, startedAt);
  } catch (error) {
    result = failRead(state, String(error));
  } finally {
    // A read left running would stop every later read.
    state.running = false;
  }
  if (state.stopped) return result;
  try {
    state.onRead(state);
  } catch {
    // The timer's loop waits on this read, so a throw would stop every
    // later read. The next read redraws again.
  }
  if (state.again) {
    state.again = false;
    void readBoard(exec, state);
  }
  return result;
}

/**
 * Puts the last read's question count on the hub's sidebar row with
 * `hub waiting --set-count`, so the row follows the questions even when
 * the hub agent skips `hub waiting`. It skips a failed read and one whose
 * questions went unread, since their count of 0 would hide questions.
 * A failed run changes nothing; the next read tries again.
 */
export async function showWaitingCount(exec: Exec, state: BoardState): Promise<void> {
  const board = state.last;
  if (state.error !== null || board === null || findQuestionsFailure(board) !== null) return;
  await exec("hub", ["waiting", "--set-count", String(board.questions.length)], { timeout: COUNT_TIMEOUT_MS });
}

/** Hides `question` from every read that started before now. */
export function hideSaved(state: BoardState, question: Question): void {
  state.hidden.set(formatQuestionId(question), state.now());
}

/** Returns the last read's questions minus those hidden since a save. */
export function listVisibleQuestions(state: BoardState): Question[] {
  const questions = state.last?.questions ?? [];
  return questions.filter((question) => !state.hidden.has(formatQuestionId(question)));
}

/**
 * Returns what to tell a user who opens an answer screen with nothing
 * to show, or null when a question waits.
 */
export function describeNoQuestions(state: BoardState): string | null {
  if (state.last === null) return "board not read yet; try again soon";
  if (listVisibleQuestions(state).length > 0) return null;
  const failure = findQuestionsFailure(state.last);
  return failure === null ? "No questions wait" : `questions not read: ${failure}`;
}

/**
 * Returns the `/qu` line for the waiting questions, such as
 * `questions: 3 (/qq)`. When the questions went unread it says why,
 * since a count of 0 would hide them.
 */
export function describeQuestionCount(state: BoardState): string {
  if (state.last === null) return "questions: board not read yet";
  const failure = findQuestionsFailure(state.last);
  if (failure !== null) return `questions not read: ${failure}`;
  return `questions: ${listVisibleQuestions(state).length} (/qq)`;
}

/**
 * Returns the `/qu` lines for the sessions that wait in their tabs,
 * `tabs: 2` and then one line for each, such as `  docs-fix blocked`.
 * It gives no line before the first read.
 */
export function describeWaitingSessions(state: BoardState): string[] {
  if (state.last === null) return [];
  const sessions = state.last.waiting_sessions;
  return [`tabs: ${sessions.length}`, ...sessions.map((session) => `  ${session.name} ${session.why}`)];
}

/**
 * Returns the strip's six rows for `width` columns, which hold the
 * counts, the most urgent news, and the four newest events. It always gives six
 * rows, some of them empty, so the chat below does not jump. While the
 * user is away, the top row says since when, such as `away 10:22`, and
 * only the three newest events show. Below 80
 * columns the counts use short words, such as `act 5/8`, and from 80
 * the board's, such as `active 5, max 8`.
 */
export function drawStrip(state: BoardState, width: number, paint: Paint, cut: Cut): string[] {
  const board = state.last;
  const noEvents = Array<string>(EVENT_ROWS).fill("");
  if (board === null) {
    const failed = state.error === null ? "" : paint("problem", `board not read: ${state.error}`);
    return ["reading the board...", failed, ...noEvents].map((row) => cut(row, width));
  }
  const questions = listVisibleQuestions(state).length;
  const counts = width >= WIDE_COLUMNS ? describeWide(board, questions, paint) : describeNarrow(board, questions, paint);
  const since = board.away_since;
  const away = typeof since === "string" ? [paint("held", describeAway(since, new Date(state.now())))] : [];
  // The away row takes the oldest event's place, so the strip stays six rows.
  const events = noEvents.slice(away.length).map((_row, at) => describeEvent(board.events[at], paint));
  return [...away, counts.join(" · "), describeNews(state, board, paint), ...events].map((row) => cut(row, width));
}

/** Returns the first line of a failed run's stderr without `hub: `. */
export function readErrorLine(stderr: string): string | null {
  const line = stderr.trim().split("\n")[0]?.replace(/^hub: /, "") ?? "";
  return line === "" ? null : line;
}

/** Returns the id of `question`, such as `DEMO-102 Q1`. */
function formatQuestionId(question: Question): QuestionId {
  return `${question.key} Q${question.card_number}`;
}

/** Records the outcome of one run in `state` and returns it. */
function takeReply(state: BoardState, run: ExecResult, startedAt: number): ReadResult {
  // A killed run can still report code 0, so `killed` comes first.
  if (run.killed) return failRead(state, `timed out after ${READ_TIMEOUT_MS / 1000} s`);
  if (run.code !== 0) return failRead(state, readErrorLine(run.stderr) ?? `exit ${run.code}`);
  const board = parseBoard(run.stdout);
  if (typeof board === "string") return failRead(state, `bad reply: ${board}`);
  state.last = board;
  state.error = null;
  // This read started after those saves, so its list shows the truth.
  for (const [id, savedAt] of state.hidden) {
    if (savedAt < startedAt) state.hidden.delete(id);
  }
  return { kind: "read", board };
}

/** Sets `state.error` and returns the failed result. */
function failRead(state: BoardState, reason: string): ReadResult {
  state.error = reason;
  return { kind: "failed", reason };
}

/**
 * Returns the reply, or a reason such as `no field waiting_sessions`
 * when `stdout` is not the reply of a `hub` new enough to list the
 * waiting sessions. A missing list read as empty would hide waits.
 */
function parseBoard(stdout: string): Board | string {
  let reply: unknown;
  try {
    reply = JSON.parse(stdout);
  } catch {
    return "not JSON";
  }
  if (typeof reply !== "object" || reply === null) return "not a JSON object";
  const fields: Record<string, unknown> = { ...reply };
  for (const [field, kind] of Object.entries(REQUIRED_FIELDS)) {
    if (fields[field] === undefined) return `no field ${field}`;
    if (describeKind(fields[field]) !== kind) return `bad field ${field}`;
  }
  // `drawStrip` reads inside these, so a bad one would throw on each redraw.
  if (!isStage(fields.active, "working")) return "bad field active";
  if (!isStage(fields.in_review, "failing")) return "bad field in_review";
  if (!(Array.isArray(fields.events) && fields.events.every(isEvent))) return "bad field events";
  if (!isStringArray(fields.problems)) return "bad field problems";
  const away = fields.away_since;
  const isAwayReadable = away === undefined || away === null || typeof away === "string";
  if (!isAwayReadable) return "bad field away_since";
  const sessions = fields.waiting_sessions;
  const hasSessions = Array.isArray(sessions) && sessions.every(isWaitingSession);
  if (!hasSessions) return "bad field waiting_sessions";
  // A question the screens cannot draw is left out, and a problem line
  // says so. The rest of the shape comes from `hub`, which hub's tests pin.
  const listed: unknown[] = Array.isArray(fields.questions) ? fields.questions : [];
  const questions = listed.filter(isQuestion);
  const board = { ...fields, questions } as unknown as Board;
  const dropped = listed.length - questions.length;
  if (dropped > 0) board.problems = [...board.problems, `reply: left out ${dropped} unreadable questions`];
  return board;
}

/** Returns true when `value` has every question field the screens read. */
function isQuestion(value: unknown): value is Question {
  if (typeof value !== "object" || value === null) return false;
  const fields: Record<string, unknown> = { ...value };
  const isText = (field: unknown): boolean => field === null || typeof field === "string";
  const { key, card_title, card_number, title, text, choices } = fields;
  const hasNames = typeof key === "string" && typeof card_title === "string" && typeof title === "string";
  const hasLines = isStringArray(text);
  const hasChoices = Array.isArray(choices) && choices.every(isChoice);
  const hasFields = isText(fields.recommended) && typeof fields.recommended_why === "string" && isText(fields.if_no_reply);
  return hasNames && typeof card_number === "number" && hasLines && hasChoices && hasFields;
}

/** Returns true for a choice such as `{"label": "A", "text": "keep them"}`. */
function isChoice(value: unknown): value is Choice {
  if (typeof value !== "object" || value === null) return false;
  const choice: Record<string, unknown> = { ...value };
  return typeof choice.label === "string" && typeof choice.text === "string";
}

/** Returns true for a session such as `{"name": "docs-fix", "why": "blocked"}`. */
function isWaitingSession(value: unknown): value is WaitingSession {
  if (typeof value !== "object" || value === null) return false;
  const session: Record<string, unknown> = { ...value };
  return typeof session.name === "string" && typeof session.why === "string";
}

/** Returns true for a stage such as `{"count": 5, "limit": 8, "working": 2}`. */
function isStage(value: unknown, extra: "working" | "failing"): boolean {
  if (typeof value !== "object" || value === null) return false;
  const stage: Record<string, unknown> = { ...value };
  const hasLimit = stage.limit === null || typeof stage.limit === "number";
  return typeof stage.count === "number" && hasLimit && typeof stage[extra] === "number";
}

/** Returns true for an event such as `{"time": "15:05", "text": "DEMO-118 Faster search: report"}`. */
function isEvent(value: unknown): value is BoardEvent {
  if (typeof value !== "object" || value === null) return false;
  const event: Record<string, unknown> = { ...value };
  return typeof event.time === "string" && typeof event.text === "string";
}

/** Returns true for an array whose items are all strings. */
function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

/** Returns `null`, `array`, `object`, `string` and so on for a JSON value. */
function describeKind(value: unknown): string {
  if (value === null) return "null";
  return Array.isArray(value) ? "array" : typeof value;
}

/** Returns why the question list was not read, such as `card: no default vault`. */
function findQuestionsFailure(board: Board): string | null {
  const line = board.problems.find((problem) => problem.startsWith(QUESTIONS_PROBLEM));
  return line === undefined ? null : line.slice(QUESTIONS_PROBLEM.length).trim();
}

/**
 * Returns the strip's first row in short words, such as `act 5/8`. A
 * red `!` after the review count says a pull request fails a check.
 * The row must fit a phone's 40 columns with two-digit counts and
 * limits, or its cut hides the review limit and the `!`.
 */
function describeNarrow(board: Board, questions: number, paint: Paint): string[] {
  const { active, in_review: review } = board;
  const fails = review.failing > 0 ? ` ${paint("problem", "!")}` : "";
  return [
    ...describeWaits(board, questions, null, paint),
    `act ${formatCount(active, "/", paint)}`,
    `rev ${formatCount(review, "/", paint)}${fails}`,
  ];
}

/** Returns the strip's first row in the board's own words. */
function describeWide(board: Board, questions: number, paint: Paint): string[] {
  const { active, in_review: review } = board;
  const parts = [
    ...describeWaits(board, questions, "nothing waits on you", paint),
    `active ${formatCount(active, ", max ", paint)}`,
    paint("works", `${active.working} working`),
    `in review ${formatCount(review, ", max ", paint)}`,
  ];
  if (review.failing > 0) {
    parts.push(paint("problem", review.failing === 1 ? "1 PR fails" : `${review.failing} PRs fail`));
  }
  return parts;
}

/**
 * Returns the two waiting counters, such as `/q 3` and `tab 2`, for the
 * questions `/q` lists and the sessions that wait in their tabs. A
 * caller may pass words to show in their place when both are 0. When
 * the questions went unread it gives the reason alone, in red.
 */
function describeWaits(board: Board, questions: number, whenNone: string | null, paint: Paint): string[] {
  const failure = findQuestionsFailure(board);
  if (failure !== null) return [paint("problem", `questions not read: ${failure}`)];
  const tabs = board.waiting_sessions.length;
  const counters = [`/q ${formatWaitCount(questions, paint)}`, `tab ${formatWaitCount(tabs, paint)}`];
  if (questions + tabs > 0) return counters;
  return whenNone === null ? counters : [whenNone];
}

/** Returns a waiting count, magenta when above 0 and plain at 0. */
function formatWaitCount(count: number, paint: Paint): string {
  return count > 0 ? paint("waits", String(count)) : String(count);
}

/**
 * Returns `5/8`, or `5` when the limit is unknown. Over the limit only
 * the count turns yellow, as on hub board.
 */
function formatCount(stage: StageCount, between: string, paint: Paint): string {
  if (stage.limit === null) return String(stage.count);
  const count = stage.count > stage.limit ? paint("held", String(stage.count)) : String(stage.count);
  return `${count}${between}${stage.limit}`;
}

/**
 * Returns the strip's second row, the first of a failed read, a problem
 * line, the newest waiting question and the read time.
 */
function describeNews(state: BoardState, board: Board, paint: Paint): string {
  if (state.error !== null) return paint("problem", `board not read since ${board.read_at}: ${state.error}`);
  const problem = board.problems[0];
  if (problem !== undefined) return paint("problem", `! ${problem}`);
  const question = listVisibleQuestions(state)[0];
  if (question !== undefined) return `${paint("waits", question.key)} ${question.title}`;
  return paint("quiet", `read ${board.read_at}`);
}

/**
 * Returns the away row in local time, such as `away 10:22`, with the
 * date when away began on an earlier day, such as `away 2026-12-13 17:51`,
 * as `hub status` gives it. Gives `away` alone when `since` does not parse.
 */
function describeAway(since: string, now: Date): string {
  const at = new Date(since);
  if (Number.isNaN(at.getTime())) return "away";
  const pad = (value: number): string => String(value).padStart(2, "0");
  const day = (time: Date): string => `${time.getFullYear()}-${pad(time.getMonth() + 1)}-${pad(time.getDate())}`;
  const clock = `${pad(at.getHours())}:${pad(at.getMinutes())}`;
  return day(at) === day(now) ? `away ${clock}` : `away ${day(at)} ${clock}`;
}

/** Returns one event row, such as `15:05 DEMO-118 Faster search: report`, its time dim. */
function describeEvent(event: BoardEvent | undefined, paint: Paint): string {
  return event === undefined ? "" : `${paint("quiet", event.time)} ${event.text}`;
}
