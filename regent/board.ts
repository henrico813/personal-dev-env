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

/**
 * One question a session asked with `hub ask --session`, such as `sq:7`
 * from `pr-143-review`, split into parts as a card question is.
 */
export interface SessionQuestion {
  /** The wait's ID, which `hub answer --wait` takes. */
  id: string;
  session: string;
  title: string;
  text: string[];
  choices: Choice[];
  recommended: string | null;
  recommended_why: string;
  if_no_reply: string | null;
}

/** One session that waits in its own tab, such as `docs-fix` with why `blocked`. */
export interface WaitingSession { name: string; why: string }

/** One row of the wait list, such as a `tab` wait of session `docs-fix` with the text `needs the API key`. */
export interface Wait {
  /** Such as `apv:A1c57b6`, `DEMO-12:2`, `sq:7` or `flag:docs-fix`. */
  id: string;
  /** The hub's word, such as `approval`. A word regent does not know is shown as text. */
  kind: string;
  /** A question's Q number, or null for a held question and every other kind. */
  number: number | null;
  text: string;
  card: string | null;
  session: string | null;
  /** Such as `2026-12-14T18:30:00Z`, or null for a kind that keeps no time. */
  asked_at: string | null;
  answer_with: string;
}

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

/** One approval request that waits for the user's yes or no, such as ref `A1c57b6`. */
export interface PendingApproval {
  ref: string;
  id: string;
  summary: string;
  /** Null when the session that filed it no longer runs. */
  session: string | null;
  /** Such as `3h12m`, or null when the hub could not read a time. */
  time_left: string | null;
}

/** Counts over every todo card, and the keys of the ones `cards` lists. The first `queued` keys are the pickup queue, in queue order. */
export interface TodoCounts {
  count: number;
  ready: number;
  /** How many cards the pickup queue holds. */
  queued: number;
  /** `active` while queued cards may start, else `paused`. A `hub` older than the field leaves it out. */
  queue_state?: string;
  items: string[];
}

/** A stage's count and limit. `limit` is null when `card board` failed. */
export interface StageCount { count: number; limit: number | null }

/** One card's newest event, such as `DEMO-118 Faster search: report`. */
export interface BoardEvent { time: string; text: string }

/** The whole reply of `hub board --json`. */
export interface Board {
  read_at: string;
  questions: Question[];
  /** Each saved session question, which `/q` answers with `hub answer --wait`. */
  session_questions: SessionQuestion[];
  /** The sessions that are blocked or marked "needs you", by name. */
  waiting_sessions: WaitingSession[];
  /** How many waits the wait list holds, which the hub's sidebar row shows. */
  waiting_count: number;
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
  /** Everything that waits on the user, in list order. */
  waits: Wait[];
  pending_approvals: PendingApproval[];
  todo: TodoCounts;
  blocked_count: number;
  draft_count: number;
  /** Each active and in-review card, then the todo cards `todo.items` names. */
  cards: CardRow[];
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
  /** Waits answered or ended here since the last read started, by wait ID such as `sq:7`, with the hide time in ms. */
  hiddenWaits: Map<string, number>;
  /** The open `/q` screen or `/qq` list, which redraws from each new read, or null. */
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

/** From this width the strip's first row uses the board's own words, when they fit. */
const WIDE_COLUMNS = 80;

/** How one short form of the strip's first row is built. */
interface NarrowForm { hint: string; joint: string; limits: boolean }

/**
 * The short forms, from the longest to the shortest. The row drops
 * ` /q`, then the dots, then the limits, so `act 5/16` keeps its limit longest.
 */
const NARROW_FORMS: NarrowForm[] = [
  { hint: " /q", joint: " · ", limits: true },
  { hint: "", joint: " · ", limits: true },
  { hint: "", joint: " ", limits: true },
  { hint: "", joint: " ", limits: false },
];

/**
 * The first word of a wait's row, for each kind that has a short word.
 * The hub sends no `proposal` wait yet, so no row starts with `ref`.
 */
const KIND_WORDS = new Map([
  ["fault", "!"], ["approval", "apv"], ["tab", "tab"], ["card", "card"], ["review", "rev"], ["proposal", "ref"],
]);

/** The strip's event rows; `hub board --json` gives up to five events. */
const EVENT_ROWS = 4;

/** The start of the `problems` line that says `card` failed. */
const QUESTIONS_PROBLEM = "questions:";

/** The start of the `problems` line that says the wait list went unread. */
const WAITS_PROBLEM = "waits:";

/** The fields `parseBoard` checks, with the kind each must be. */
const REQUIRED_FIELDS = {
  read_at: "string", questions: "array", session_questions: "array", waiting_sessions: "array", active: "object",
  in_review: "object", events: "array", problems: "array", waiting_count: "number",
  waits: "array", pending_approvals: "array", todo: "object", blocked_count: "number",
  draft_count: "number", cards: "array",
} as const;

/** The lists whose rows `parseBoard` checks one by one, each with its check. */
const ROW_CHECKS: Record<string, (value: unknown) => boolean> = {
  questions: isQuestion, session_questions: isSessionQuestion, waits: isWait, pending_approvals: isPendingApproval, cards: isCardRow,
};

/** Makes an empty state. */
export function makeBoardState(onRead: (state: BoardState) => void, now = Date.now): BoardState {
  const flags = { running: false, again: false, stopped: false };
  return { last: null, error: null, ...flags, hidden: new Map(), hiddenWaits: new Map(), screen: null, onRead, now };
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
 * Puts the length of the last read's wait list on the hub's sidebar row
 * with `hub waiting --set-count`, so the row follows the waits even when
 * the hub agent skips `hub waiting`. It skips a failed read and one whose
 * questions or wait list went unread, since their count would hide waits.
 * A failed run changes nothing; the next read tries again.
 */
export async function showWaitingCount(exec: Exec, state: BoardState): Promise<void> {
  const board = state.last;
  if (state.error !== null || board === null) return;
  const questionsUnread = findQuestionsFailure(board) !== null;
  const waitsUnread = board.problems.some((problem) => problem.startsWith(WAITS_PROBLEM));
  if (questionsUnread || waitsUnread) return;
  await exec("hub", ["waiting", "--set-count", String(board.waiting_count)], { timeout: COUNT_TIMEOUT_MS });
}

/** Hides `question` from every read that started before now. */
export function hideSaved(state: BoardState, question: Question): void {
  state.hidden.set(formatQuestionId(question), state.now());
  hideWait(state, `${question.key}:${question.card_number}`);
}

/** Hides the wait with ID `waitId`, such as `flag:docs-fix`, from every read that started before now. */
export function hideWait(state: BoardState, waitId: string): void {
  state.hiddenWaits.set(waitId, state.now());
}

/** Returns true when `wait` was answered or ended since the last read started. */
export function isWaitHidden(state: BoardState, wait: Wait): boolean {
  return state.hiddenWaits.has(wait.id);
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
 * Returns what a screen says in place of the board before the first
 * good read. A failed read gives its reason, such as
 * `board not read: update hub: no field waits`, since waiting does not
 * fix one.
 */
export function describeNoBoard(state: BoardState): string {
  return state.error === null ? "board not read yet; try again soon" : `board not read: ${state.error}`;
}

/**
 * Returns the last read without the waits answered or ended since it
 * started, and with `waiting_count` lowered by their number, or null
 * before the first read. The strip and `/board` draw from it, so both
 * count the same waits.
 */
export function makeVisibleBoard(state: BoardState): Board | null {
  const board = state.last;
  if (board === null) return null;
  const waits = board.waits.filter((wait) => !isWaitHidden(state, wait));
  const hiddenCount = board.waits.length - waits.length;
  return { ...board, waits, waiting_count: Math.max(0, board.waiting_count - hiddenCount) };
}

/**
 * Returns why the board has no wait count, such as
 * `waits not read: no run folder`, or null when the waits were read.
 */
export function findUnreadReason(board: Board): string | null {
  const questions = findQuestionsFailure(board);
  if (questions !== null) return `questions not read: ${questions}`;
  const line = board.problems.find((problem) => problem.startsWith(WAITS_PROBLEM));
  return line === undefined ? null : `waits not read: ${line.slice(WAITS_PROBLEM.length).trim()}`;
}

/**
 * Returns one wait as a row, such as `tab docs-fix needs the API key`
 * or `Q3 DEMO-12 Push now?`. The first word is padded to `markWidth`
 * columns, so the rows of a list line up.
 */
export function describeWait(wait: Wait, markWidth = 0): string {
  const asksQuestion = wait.kind === "question" || wait.kind === "session_question";
  // A kind with no short word, such as one a newer hub adds, shows as the hub's own word.
  const mark = asksQuestion ? `Q${wait.number ?? ""}` : KIND_WORDS.get(wait.kind) ?? wait.kind;
  return [mark.padEnd(markWidth), nameWaitOwner(wait), wait.text].filter((part) => part !== "").join(" ");
}

/**
 * Returns the strip's first row in the longest form that fits `width`
 * columns, such as `9 wait apv 1 act 3/16 rev 3/12 ! q 2` at 40. Every
 * count of up to three digits fits 40 columns; the caller cuts a longer
 * row.
 */
export function describeStripRow(board: Board, width: number, paint: Paint): string {
  const narrow = NARROW_FORMS.map((form) => (painter: Paint) => describeNarrow(board, form, painter));
  const wide = width >= WIDE_COLUMNS ? [(painter: Paint) => describeWide(board, painter)] : [];
  const forms = [...wide, ...narrow];
  // Color codes take no column, so each form is measured without them.
  const paintNothing: Paint = (_kind, text) => text;
  const fitting = forms.find((form) => form(paintNothing).length <= width) ?? forms[forms.length - 1];
  return fitting(paint);
}

/**
 * Returns the strip's six rows for `width` columns, which hold the
 * counts, the most urgent news and the four newest events, with empty
 * rows so the chat below does not jump. While the user is away, the top
 * row says since when, such as `away 10:22`, and only the three newest
 * events show.
 */
export function drawStrip(state: BoardState, width: number, paint: Paint, cut: Cut): string[] {
  const board = makeVisibleBoard(state);
  const noEvents = Array<string>(EVENT_ROWS).fill("");
  if (board === null) {
    const failed = state.error === null ? "" : paint("problem", `board not read: ${state.error}`);
    return ["reading the board...", failed, ...noEvents].map((row) => cut(row, width));
  }
  const since = board.away_since;
  const away = typeof since === "string" ? [paint("held", describeAway(since, new Date(state.now())))] : [];
  // The away row takes the oldest event's place, so the strip stays six rows.
  const events = noEvents.slice(away.length).map((_row, at) => describeEvent(board.events[at], paint));
  const counts = describeStripRow(board, width, paint);
  return [...away, counts, describeNews(state.error, board, paint), ...events].map((row) => cut(row, width));
}

/** Returns the queued cards' keys in queue order, such as `["DEMO-22", "DEMO-21"]` for `q1` and `q2`. */
export function listQueuedKeys(todo: TodoCounts): string[] {
  return todo.items.slice(0, todo.queued);
}

/** Returns the first line of a failed run's stderr without `hub: `. */
export function readErrorLine(stderr: string): string | null {
  const line = stderr.trim().split("\n")[0]?.replace(/^hub: /, "") ?? "";
  return line === "" ? null : line;
}

/** Returns the id of `question`, such as `DEMO-102 Q1`. */
export function formatQuestionId(question: Question): QuestionId {
  return `${question.key} Q${question.card_number}`;
}

/** Records the outcome of one run in `state` and returns it. */
function takeReply(state: BoardState, run: ExecResult, startedAt: number): ReadResult {
  // A killed run can still report code 0, so `killed` comes first.
  if (run.killed) return failRead(state, `timed out after ${READ_TIMEOUT_MS / 1000} s`);
  if (run.code !== 0) return failRead(state, readErrorLine(run.stderr) ?? `exit ${run.code}`);
  const board = parseBoard(run.stdout);
  if (typeof board === "string") return failRead(state, board);
  state.last = board;
  state.error = null;
  // This read started after those saves, so its list shows the truth.
  for (const [id, savedAt] of state.hidden) {
    if (savedAt < startedAt) state.hidden.delete(id);
  }
  for (const [id, hiddenAt] of state.hiddenWaits) {
    if (hiddenAt < startedAt) state.hiddenWaits.delete(id);
  }
  return { kind: "read", board };
}

/** Sets `state.error` and returns the failed result. */
function failRead(state: BoardState, reason: string): ReadResult {
  state.error = reason;
  return { kind: "failed", reason };
}

/**
 * Returns the reply, or why `stdout` is not one, such as
 * `update hub: no field waits` from an older `hub`. A missing list is
 * never read as empty, since that would hide waits.
 */
export function parseBoard(stdout: string): Board | string {
  let reply: unknown;
  try {
    reply = JSON.parse(stdout);
  } catch {
    return "bad reply: not JSON";
  }
  if (typeof reply !== "object" || reply === null) return "bad reply: not a JSON object";
  const fields: Record<string, unknown> = { ...reply };
  for (const [field, kind] of Object.entries(REQUIRED_FIELDS)) {
    if (fields[field] === undefined) return `update hub: no field ${field}`;
    if (describeKind(fields[field]) !== kind) return `bad reply: bad field ${field}`;
  }
  // `drawStrip` reads inside these, so a bad one would throw on each redraw.
  if (!isStage(fields.active, "working")) return "bad reply: bad field active";
  if (!isStage(fields.in_review, "failing")) return "bad reply: bad field in_review";
  if (!(Array.isArray(fields.events) && fields.events.every(isEvent))) return "bad reply: bad field events";
  const { problems } = fields;
  if (!isStringArray(problems)) return "bad reply: bad field problems";
  if (!isTodoCounts(fields.todo)) return "bad reply: bad field todo";
  const away = fields.away_since;
  const isAwayReadable = away === undefined || away === null || typeof away === "string";
  if (!isAwayReadable) return "bad reply: bad field away_since";
  const sessions = fields.waiting_sessions;
  const hasSessions = Array.isArray(sessions) && sessions.every(isWaitingSession);
  if (!hasSessions) return "bad reply: bad field waiting_sessions";
  // A row the screens cannot draw is left out, and a problem line says
  // so. The rest of the shape comes from `hub`, which hub's tests pin.
  const noted = [...problems];
  const rows: Record<string, unknown[]> = {};
  for (const [field, isReadable] of Object.entries(ROW_CHECKS)) {
    const value = fields[field];
    const listed: unknown[] = Array.isArray(value) ? value : [];
    const readable = listed.filter(isReadable);
    rows[field] = readable;
    const dropped = listed.length - readable.length;
    if (dropped > 0) noted.push(`reply: left out ${dropped} unreadable ${field}`);
  }
  return { ...fields, ...rows, problems: noted } as unknown as Board;
}

/** Returns true for null or a string, as an optional text field holds. */
function isOptionalText(value: unknown): boolean {
  return value === null || typeof value === "string";
}

/** Returns true when `value` has every wait field the screens read. */
function isWait(value: unknown): value is Wait {
  if (typeof value !== "object" || value === null) return false;
  const wait: Record<string, unknown> = { ...value };
  const hasNames = typeof wait.id === "string" && typeof wait.kind === "string" && typeof wait.text === "string";
  const hasNumber = wait.number === null || typeof wait.number === "number";
  const hasOwner = isOptionalText(wait.card) && isOptionalText(wait.session);
  const hasAnswer = isOptionalText(wait.asked_at) && typeof wait.answer_with === "string";
  return hasNames && hasNumber && hasOwner && hasAnswer;
}

/** Returns true when `value` has every card field the screens read. */
function isCardRow(value: unknown): value is CardRow {
  if (typeof value !== "object" || value === null) return false;
  const card: Record<string, unknown> = { ...value };
  const names = [card.key, card.project, card.title, card.stage, card.readiness, card.next];
  const hasNames = names.every((name) => typeof name === "string");
  const hasNotes = [card.waiting_on, card.next_detail, card.work_summary].every(isOptionalText);
  return hasNames && hasNotes && typeof card.needs_owner === "boolean";
}

/** Returns true for an approval such as `{"ref": "A1c57b6", "id": "0d4c", "summary": "demo #358 merge", "session": null, "time_left": "3h12m"}`. */
function isPendingApproval(value: unknown): value is PendingApproval {
  if (typeof value !== "object" || value === null) return false;
  const approval: Record<string, unknown> = { ...value };
  const hasNames = [approval.ref, approval.id, approval.summary].every((name) => typeof name === "string");
  return hasNames && isOptionalText(approval.session) && isOptionalText(approval.time_left);
}

/** Returns true for todo counts such as `{"count": 4, "ready": 2, "queued": 0, "items": ["DEMO-20"]}`. */
function isTodoCounts(value: unknown): value is TodoCounts {
  if (typeof value !== "object" || value === null) return false;
  const todo: Record<string, unknown> = { ...value };
  const hasCounts = [todo.count, todo.ready, todo.queued].every((count) => typeof count === "number");
  return hasCounts && isStringArray(todo.items);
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

/** Returns true when `value` has every session question field `/q` reads. */
function isSessionQuestion(value: unknown): value is SessionQuestion {
  if (typeof value !== "object" || value === null) return false;
  const fields: Record<string, unknown> = { ...value };
  const { id, session, title, text, choices } = fields;
  const hasNames = [id, session, title].every((name) => typeof name === "string");
  const hasChoices = Array.isArray(choices) && choices.every(isChoice);
  const hasFields = isOptionalText(fields.recommended) && typeof fields.recommended_why === "string" && isOptionalText(fields.if_no_reply);
  return hasNames && isStringArray(text) && hasChoices && hasFields;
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
 * Returns the word after a wait's kind, an approval's reference such as
 * `A1c57b6`, else the wait's session or card. A fault gets none, since
 * its text already names what failed.
 */
function nameWaitOwner(wait: Wait): string {
  if (wait.kind === "fault") return "";
  if (wait.kind === "approval") return wait.id.replace(/^apv:/, "");
  return wait.session ?? wait.card ?? "";
}

/**
 * Returns the first row in short words, such as
 * `9 wait /q · apv 1 · act 5/16 · rev 3/12 ! · q 12`. A red `!` says a
 * pull request fails a check, `apv` shows only when an approval waits,
 * and `q` counts the ready cards.
 */
function describeNarrow(board: Board, form: NarrowForm, paint: Paint): string {
  const { active, in_review: review } = board;
  const unread = findUnreadReason(board);
  const waits = `${formatWaitCount(board.waiting_count, paint)} wait${form.hint}`;
  const approvals = board.pending_approvals.length;
  const fails = review.failing > 0 ? ` ${paint("problem", "!")}` : "";
  const parts = [
    unread === null ? waits : paint("problem", unread),
    ...(approvals > 0 ? [`apv ${approvals}`] : []),
    `act ${formatCount(active, form.limits, paint)}`,
    `rev ${formatCount(review, form.limits, paint)}${fails}`,
    `q ${board.todo.ready}`,
  ];
  return parts.join(form.joint);
}

/**
 * Returns the first row in the board's own words, such as
 * `2 wait on you (/q) · active 5/16 (3 working) · in review 3/12 · 12 ready`.
 */
function describeWide(board: Board, paint: Paint): string {
  const { active, in_review: review } = board;
  const unread = findUnreadReason(board);
  const count = board.waiting_count;
  const counted = `${formatWaitCount(count, paint)} ${count === 1 ? "waits" : "wait"} on you (/q)`;
  const waits = count === 0 ? "nothing waits on you" : counted;
  const approvals = board.pending_approvals.length;
  const failing = review.failing === 1 ? "1 PR fails" : `${review.failing} PRs fail`;
  const fails = review.failing > 0 ? ` (${paint("problem", failing)})` : "";
  const parts = [
    unread === null ? waits : paint("problem", unread),
    ...(approvals > 0 ? [approvals === 1 ? "1 approval" : `${approvals} approvals`] : []),
    `active ${formatCount(active, true, paint)} (${paint("works", `${active.working} working`)})`,
    `in review ${formatCount(review, true, paint)}${fails}`,
    `${board.todo.ready} ready`,
  ];
  return parts.join(" · ");
}

/** Returns a waiting count, magenta when above 0 and plain at 0. */
function formatWaitCount(count: number, paint: Paint): string {
  return count > 0 ? paint("waits", String(count)) : String(count);
}

/**
 * Returns `5/8`, or `5` when the limit is unknown or `showLimit` is
 * false. Over the limit only the count turns yellow, as on hub board.
 */
function formatCount(stage: StageCount, showLimit: boolean, paint: Paint): string {
  if (stage.limit === null) return String(stage.count);
  const count = stage.count > stage.limit ? paint("held", String(stage.count)) : String(stage.count);
  return showLimit ? `${count}/${stage.limit}` : count;
}

/**
 * Returns the strip's second row, the first of a failed read, a problem
 * line, the newest wait and the read time.
 */
function describeNews(error: string | null, board: Board, paint: Paint): string {
  if (error !== null) return paint("problem", `board not read since ${board.read_at}: ${error}`);
  const problem = board.problems[0];
  if (problem !== undefined) return paint("problem", `! ${problem}`);
  const newest = findNewestWait(board.waits);
  if (newest !== undefined) return describeWait(newest);
  return paint("quiet", `read ${board.read_at}`);
}

/**
 * Returns the wait with the latest `asked_at`, or the first wait when
 * none has a time, as an approval and a review have none.
 */
function findNewestWait(waits: Wait[]): Wait | undefined {
  let newest = waits[0];
  let newestAt = Number.NEGATIVE_INFINITY;
  for (const wait of waits) {
    const askedAt = wait.asked_at === null ? Number.NaN : Date.parse(wait.asked_at);
    if (askedAt > newestAt) {
      newest = wait;
      newestAt = askedAt;
    }
  }
  return newest;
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
