/**
 * The `/qr` and `/ql` card lists, one stage at a time. It takes the
 * stage's cards from the last board read, holds the vim move, and
 * draws a card's detail. `/qt` reads every todo card from one
 * `hub board --json --todo` reply and starts one with `hub start`,
 * after a confirm line. It adds cards to the pickup queue, takes them
 * off and moves them with `hub queue`. It imports nothing from Pi at
 * run time, so `node --test` runs its tests. Start with
 * `listStageCards`, and for `/qt` with `pressTodoKey` and
 * `drawTodoScreen`.
 */
import { type ActResult, type Board, type CardRow, type Cut, type Exec, type ExecResult, listQueuedKeys, parseBoard, readErrorLine } from "./board.ts";
import { wrapWords } from "./help.ts";
import { PHONE_COLUMNS } from "./queue.ts";

/** A card stage a queue screen lists. */
export type StageName = "active" | "in-review";

/** How a problem line of the board reply starts when the hub could not read the cards. */
const CARDS_PROBLEM = "cards:";

/** Board reads have taken up to 63 s. */
const BOARD_TIMEOUT_MS = 180_000;

/** A dry run asks the routing script for the model, which can take a minute. */
const PREVIEW_TIMEOUT_MS = 120_000;

/** A start writes the handoff, moves the card and opens the worker's tab. */
const START_TIMEOUT_MS = 180_000;

/** `hub queue add`, `remove` and `move` each read every card with `card list`, as a board read does. */
const QUEUE_TIMEOUT_MS = 120_000;

/** Rows of the todo list, so the key hints stay on a 16-line phone screen. */
const TODO_ROWS = 3;

/** Short readiness labels for a list row. Any other word shows as hub printed it. */
const READINESS_LABELS = new Map([
  ["ready", "rdy"],
  ["waiting_on", "wait"],
  ["needs_criteria", "crit"],
]);

/** The `hub queue move` flag of each move key. */
const QUEUE_MOVE_FLAGS = new Map([
  ["K", "--up"],
  ["J", "--down"],
]);

const LIST_HINT = "j/k Enter s start q queue K/J ? Esc";
const DETAIL_HINT = "s start  Esc back";
const CONFIRM_KEYS = "Enter / Esc";
const NO_RUN = "no run folder; set HUB_RUN or run hub next --run DIR";

/**
 * How long the confirm line must show before Enter starts the card,
 * the wait hub's board uses, so an Enter typed ahead starts nothing.
 */
export const CONFIRM_WAIT_MS = 1000;

/** One card of a stage, with its next step in the hub's words, such as `fix_ci (PR #336 fails)`. */
export interface StageCard {
  key: string;
  title: string;
  next: string;
}

/** The pickup queue as the board reply gives it. */
export interface TodoQueue {
  /** The queued cards' keys, `q1` first. */
  keys: string[];
  /** `active` or `paused`, or null from a `hub` that sends no state. */
  state: string | null;
}

/** The queue of a screen opened with no queue, and of a failed read. */
const NO_QUEUE: TodoQueue = { keys: [], state: null };

/** The todo cards in hub's order and the queue, or why none were read. */
export interface TodoRead {
  cards: CardRow[];
  queue: TodoQueue;
  error: string | null;
}

/** The confirm line's card, project and model. Enter starts these, in the run the model was read in. */
export interface TodoConfirm {
  kind: "confirm";
  key: string;
  project: string;
  model: string;
  run: string;
  /** When the line first showed, in the clock's milliseconds. */
  shownAt: number;
}

/** The confirm line of `q` while the queue is on, since a queued card may then start by itself. Enter adds `key`. */
export interface QueueConfirm {
  kind: "queue-confirm";
  key: string;
  /** When the line first showed, in the clock's milliseconds. */
  shownAt: number;
}

/**
 * The views of `/qt`, which are the list, a card's detail, the wait
 * for the model, the two confirm lines, a running start and a running
 * `hub queue` with its read of the list.
 */
export type TodoView =
  | { kind: "list" }
  | { kind: "detail" }
  | { kind: "reading"; key: string }
  | TodoConfirm
  | QueueConfirm
  | { kind: "starting"; key: string }
  | { kind: "queueing"; line: string };

/** The `/qt` screen. `pressTodoKey` changes it in place, and `drawTodoScreen` draws it. */
export interface TodoScreen {
  cards: CardRow[];
  selected: number;
  view: TodoView;
  /** The last start's or `hub queue`'s line or a refusal, shown on the list until the next key. */
  note: string | null;
  /** The run folder that `hub start` and its dry run name, or null when none is known. */
  run: string | null;
  queue: TodoQueue;
}

/** Whether a key keeps the screen, closes it, or closes it and prints the help. */
export type TodoOutcome = "stay" | "close" | "help";

/**
 * Returns the cards of `stage` from the board reply, in reply order,
 * each with the hub's next step, such as `fix_ci (PR #336 fails)`. It
 * runs no command, so the screen opens at once.
 */
export function listStageCards(board: Board, stage: StageName): StageCard[] {
  return board.cards
    .filter((card) => card.stage === stage)
    .map((card) => {
      const next = card.next_detail === null ? card.next : `${card.next} (${card.next_detail})`;
      return { key: card.key, title: card.title, next };
    });
}

/**
 * Reads every todo card, in hub's order, and the pickup queue from one
 * `hub board --json --todo` reply. The strip's read lists only the
 * first 20, so `/qt` cannot use it. A failed or malformed reply gives no
 * cards, no queue and the reason, as does a reply whose `cards:` problem
 * line says hub could not read the cards.
 */
export async function readTodoCards(exec: Exec): Promise<TodoRead> {
  const run = await exec("hub", ["board", "--json", "--todo"], { timeout: BOARD_TIMEOUT_MS });
  if (run.killed) return { cards: [], queue: NO_QUEUE, error: "timed out" };
  if (run.code !== 0) return { cards: [], queue: NO_QUEUE, error: readErrorLine(run.stderr) ?? `exit ${run.code}` };
  const board = parseBoard(run.stdout);
  if (typeof board === "string") return { cards: [], queue: NO_QUEUE, error: board };
  // Hub sends an empty card list when `card list` fails, which must not read as no todo cards.
  const cardsProblem = board.problems.find((problem) => problem.startsWith(CARDS_PROBLEM));
  if (cardsProblem !== undefined) return { cards: [], queue: NO_QUEUE, error: cardsProblem.slice(CARDS_PROBLEM.length).trim() };
  const queue = { keys: listQueuedKeys(board.todo), state: board.todo.queue_state ?? null };
  return { cards: board.cards.filter((card) => card.stage === "todo"), queue, error: null };
}

/**
 * Reads the model a start of `key` in the run folder `run` would use,
 * with `hub start --run DIR KEY --dry-run --json`, for the confirm
 * line. It starts nothing, and a refusal comes back as hub's own line.
 */
export async function previewStart(key: string, run: string, exec: Exec): Promise<{ model: string } | ActResult> {
  const dryRun = await exec("hub", ["start", "--run", run, key, "--dry-run", "--json"], { timeout: PREVIEW_TIMEOUT_MS });
  if (dryRun.killed) return { ok: false, line: "hub start timed out", reread: false };
  if (dryRun.code !== 0) {
    return { ok: false, line: readErrorLine(dryRun.stderr) ?? `hub start: exit ${dryRun.code}`, reread: false };
  }
  const model = readModelField(dryRun.stdout);
  if (model === "") return { ok: false, line: "hub start gave no model", reread: false };
  return { model };
}

/**
 * Runs `hub start --run DIR KEY --model MODEL`, so the worker starts in
 * the run and on the model the dry run read. Every result asks for a
 * new board read, since a start that failed partway may have moved the
 * card.
 */
export async function startCard(key: string, model: string, run: string, exec: Exec): Promise<ActResult> {
  const started = await exec("hub", ["start", "--run", run, key, "--model", model], { timeout: START_TIMEOUT_MS });
  if (started.killed) return { ok: false, line: "hub start timed out; check the card", reread: true };
  if (started.code !== 0) {
    return { ok: false, line: readErrorLine(started.stderr) ?? `hub start: exit ${started.code}`, reread: true };
  }
  return { ok: true, line: `started ${key} on ${model}`, reread: true };
}

/** Returns a new `/qt` screen on the first of `cards`, whose starts go to the run folder `run`. */
export function makeTodoScreen(cards: CardRow[], run: string | null, queue: TodoQueue = NO_QUEUE): TodoScreen {
  return { cards, selected: 0, view: { kind: "list" }, note: null, run, queue };
}

/**
 * Acts on one key of `/qt`, named `enter`, `escape` or its character,
 * and calls `redraw` after each change. Only `enter` on a confirm line
 * that `readClock` says has shown for `CONFIRM_WAIT_MS` starts a card,
 * and it starts the card and model that line shows. `q` adds the
 * selected card to the pickup queue, or takes a queued card off, and
 * `K` and `J`, shift-k and shift-j, move a queued card up or down.
 */
export async function pressTodoKey(
  screen: TodoScreen,
  key: string,
  exec: Exec,
  redraw: () => void,
  readClock: () => number = Date.now,
): Promise<TodoOutcome> {
  const view = screen.view;
  // A start or a queue change is running, so no key acts. A second Enter cannot start the card again,
  // and a key cannot act on a row the coming read moves.
  const isRunning = view.kind === "starting" || view.kind === "queueing";
  if (isRunning) return "stay";
  screen.note = null;
  if (view.kind === "confirm") {
    if (isConfirmAccepted(key, view.shownAt, readClock)) await startConfirmedCard(screen, view, exec, redraw);
    if (key === "escape") screen.view = { kind: "list" };
  } else if (view.kind === "queue-confirm") {
    if (isConfirmAccepted(key, view.shownAt, readClock)) await changeQueue(screen, view.key, ["add", view.key], exec, redraw);
    if (key === "escape") screen.view = { kind: "list" };
  } else if (view.kind === "reading") {
    if (key === "escape") screen.view = { kind: "list" };
  } else if (key === "s") {
    await showStartConfirm(screen, exec, redraw, readClock);
  } else if (view.kind === "detail") {
    if (key === "escape") screen.view = { kind: "list" };
  } else if (key === "escape") {
    return "close";
  } else if (key === "?") {
    return "help";
  } else if (key === "enter") {
    screen.view = { kind: "detail" };
  } else if (key === "q") {
    await pressQueueKey(screen, exec, redraw, readClock);
  } else if (QUEUE_MOVE_FLAGS.has(key)) {
    await moveQueuedCard(screen, key, exec, redraw);
  } else {
    screen.selected = moveStageSelection(screen.selected, key, screen.cards.length);
  }
  redraw();
  return "stay";
}

/**
 * Returns the screen's lines, none wider than `width` or 40 columns,
 * whichever is less. Titles are cut, and the confirm line, a refusal
 * and a criterion wrap at spaces so the user reads all of them.
 */
export function drawTodoScreen(screen: TodoScreen, width: number, cut: Cut): string[] {
  const columns = Math.min(width, PHONE_COLUMNS);
  const view = screen.view;
  if (view.kind === "confirm") return drawConfirm(`Start ${view.key} in ${view.project} on ${view.model}?`, columns, cut);
  if (view.kind === "queue-confirm") return drawConfirm(`Queue ${view.key}?`, columns, cut);
  if (view.kind === "reading") return [...wrapWords(`reading the model for ${view.key}...`, columns, ""), cut("Esc cancel", columns)];
  if (view.kind === "starting") return wrapWords(`starting ${view.key}...`, columns, "");
  if (view.kind === "queueing") return [cut(view.line, columns)];
  const note = screen.note === null ? [] : wrapWords(screen.note, columns, "");
  const card = screen.cards[screen.selected];
  if (card === undefined) return [cut("no todo cards", columns), ...note, cut("Esc close", columns)];
  if (view.kind === "detail") return [...drawTodoDetail(card, columns, cut), cut(DETAIL_HINT, columns)];
  const lastStart = Math.max(screen.cards.length - TODO_ROWS, 0);
  const first = Math.min(Math.max(screen.selected - 1, 0), lastStart);
  const rows = screen.cards
    .slice(first, first + TODO_ROWS)
    .map((row, place) => cut(drawTodoRow(row, first + place === screen.selected, screen.queue), columns));
  const heading = cut(`Todo ${screen.selected + 1} of ${screen.cards.length}${describeQueueState(screen.queue)}`, columns);
  return [heading, ...rows, ...note, cut(LIST_HINT, columns)];
}

/**
 * Reads the model for the selected card, then shows the confirm line or
 * hub's refusal. With no run folder it asks hub nothing and says so.
 */
async function showStartConfirm(screen: TodoScreen, exec: Exec, redraw: () => void, readClock: () => number): Promise<void> {
  const card = screen.cards[screen.selected];
  if (card === undefined) return;
  const run = screen.run;
  if (run === null) {
    screen.view = { kind: "list" };
    screen.note = NO_RUN;
    return;
  }
  const reading: TodoView = { kind: "reading", key: card.key };
  screen.view = reading;
  redraw();
  const preview = await previewStart(card.key, run, exec);
  // Esc during the read left this view, so a late reply must not open a confirm line.
  if (screen.view !== reading) return;
  if ("model" in preview) {
    screen.view = { kind: "confirm", key: card.key, project: card.project, model: preview.model, run, shownAt: readClock() };
  } else {
    screen.view = { kind: "list" };
    screen.note = preview.line;
  }
}

/** Starts the card of the confirm line on its model and in its run, reads the list again when hub's result asks, and shows hub's line. */
async function startConfirmedCard(screen: TodoScreen, confirm: TodoConfirm, exec: Exec, redraw: () => void): Promise<void> {
  screen.view = { kind: "starting", key: confirm.key };
  redraw();
  const result = await startCard(confirm.key, confirm.model, confirm.run, exec);
  screen.note = result.reread ? await rereadTodoCards(screen, confirm.key, result.line, exec) : result.line;
  screen.view = { kind: "list" };
}

/**
 * Takes the selected card off the pickup queue, or adds it. While the
 * queue is on, adding opens a confirm line first, since the card may
 * then start by itself.
 */
async function pressQueueKey(screen: TodoScreen, exec: Exec, redraw: () => void, readClock: () => number): Promise<void> {
  const card = screen.cards[screen.selected];
  if (card === undefined) return;
  if (screen.queue.keys.includes(card.key)) {
    await changeQueue(screen, card.key, ["remove", card.key], exec, redraw);
  } else if (screen.queue.state === "active") {
    screen.view = { kind: "queue-confirm", key: card.key, shownAt: readClock() };
  } else {
    await changeQueue(screen, card.key, ["add", card.key], exec, redraw);
  }
}

/** Moves the selected card one place with `K` or `J` when it is queued. Hub keeps a card at either end where it is. */
async function moveQueuedCard(screen: TodoScreen, key: string, exec: Exec, redraw: () => void): Promise<void> {
  const flag = QUEUE_MOVE_FLAGS.get(key);
  if (flag === undefined) return;
  const card = screen.cards[screen.selected];
  if (card === undefined) return;
  if (!screen.queue.keys.includes(card.key)) return;
  await changeQueue(screen, card.key, ["move", card.key, flag], exec, redraw);
}

/**
 * Runs `hub queue ARGS` for the card `key`, then always reads the list
 * again, since a refusal such as `DEMO-12 not queued` means the screen
 * was old. The note is hub's line or refusal, or a timeout line.
 */
async function changeQueue(screen: TodoScreen, key: string, args: string[], exec: Exec, redraw: () => void): Promise<void> {
  const verbs: Record<string, string> = { add: "queueing", remove: "removing", move: "moving" };
  screen.view = { kind: "queueing", line: `${verbs[args[0]]} ${key}...` };
  redraw();
  const run = await exec("hub", ["queue", ...args], { timeout: QUEUE_TIMEOUT_MS });
  screen.note = await rereadTodoCards(screen, key, readQueueLine(run), exec);
  screen.view = { kind: "list" };
}

/** Returns hub's line for a `hub queue` run, such as `queued DEMO-12 as q3` or the refusal `DEMO-12 not queued`. */
function readQueueLine(run: ExecResult): string {
  if (run.killed) return "hub queue timed out; check the queue";
  if (run.code !== 0) return readErrorLine(run.stderr) ?? `hub queue: exit ${run.code}`;
  return run.stdout.trim().split("\n")[0] ?? "";
}

/**
 * Reads the todo cards again and keeps the selection on `key` while the
 * list holds it, so a second key acts on the same card. Returns `line`,
 * with the read's error after it when the read failed.
 */
async function rereadTodoCards(screen: TodoScreen, key: string, line: string, exec: Exec): Promise<string> {
  const read = await readTodoCards(exec);
  if (read.error !== null) return `${line}; cards not read: ${read.error}`;
  screen.cards = read.cards;
  screen.queue = read.queue;
  const row = read.cards.findIndex((card) => card.key === key);
  screen.selected = row === -1 ? moveStageSelection(screen.selected, "", read.cards.length) : row;
  return line;
}

/** Whether `key` is an Enter on a confirm line that has shown for `CONFIRM_WAIT_MS`, so an Enter typed ahead does nothing. */
function isConfirmAccepted(key: string, shownAt: number, readClock: () => number): boolean {
  const isEnter = key === "enter";
  const hasWaited = readClock() - shownAt >= CONFIRM_WAIT_MS;
  return isEnter && hasWaited;
}

/** Returns a confirm line, such as `Queue DEMO-12? Enter / Esc`, on one line when it fits, else wrapped with `Enter / Esc` alone at the end. */
function drawConfirm(question: string, columns: number, cut: Cut): string[] {
  const whole = `${question} ${CONFIRM_KEYS}`;
  if (whole.length <= columns) return [whole];
  return [...wrapWords(question, columns, ""), cut(CONFIRM_KEYS, columns)];
}

/**
 * Returns one list row, such as `> rdy  DEMO-12 Faster search` for the
 * selected card. A queued card shows its place instead, such as `q1`.
 */
function drawTodoRow(card: CardRow, isSelected: boolean, queue: TodoQueue): string {
  const place = queue.keys.indexOf(card.key);
  const readiness = READINESS_LABELS.get(card.readiness) ?? card.readiness;
  const label = place === -1 ? readiness : `q${place + 1}`;
  return `${isSelected ? ">" : " "} ${label.padEnd(4)} ${card.key} ${card.title}`;
}

/**
 * Returns the heading's end, such as ` · queue on · 3 queued`. It is
 * empty when `hub` sends no state and no card is queued. The state
 * comes first, so a cut on a narrow phone keeps whether `q` asks.
 */
function describeQueueState(queue: TodoQueue): string {
  const state = queue.state === null ? "" : ` · queue ${queue.state === "active" ? "on" : "off"}`;
  const count = queue.keys.length > 0 ? ` · ${queue.keys.length} queued` : "";
  return `${state}${count}`;
}

/** Returns a card's title, project, readiness and work summary, which is its first criterion until a worker reports. */
function drawTodoDetail(card: CardRow, columns: number, cut: Cut): string[] {
  const summary = (card.work_summary ?? "no criterion").replace(/\s+/g, " ").trim();
  return [
    cut(`${card.key} ${card.title}`, columns),
    cut(`project: ${card.project}`, columns),
    ...wrapWords(describeReadiness(card), columns, ""),
    ...wrapWords(summary, columns, ""),
  ];
}

/** Returns hub's readiness word in plain words, such as `waits on DEMO-9`. */
function describeReadiness(card: CardRow): string {
  if (card.readiness === "ready") return "ready";
  if (card.readiness === "needs_criteria") return "needs criteria";
  if (card.readiness === "waiting_on") return `waits on ${card.waiting_on ?? "another card"}`;
  return card.readiness;
}

/** Returns the `model` text of the dry run's JSON line, or "" when the line is not JSON or has none. */
function readModelField(stdout: string): string {
  let reply: unknown;
  try {
    reply = JSON.parse(stdout);
  } catch {
    return "";
  }
  if (typeof reply !== "object" || reply === null) return "";
  const fields: Record<string, unknown> = { ...reply };
  return typeof fields.model === "string" ? fields.model : "";
}

/**
 * Returns the line a stage list shows above its cards when they may be
 * old or not all there, or null when the last read gave them all. It
 * gives `board not read since 15:06: no vault` after a failed read, and
 * `cards not read: card: no default vault` from the hub's problem line.
 */
export function describeListWarning(board: Board, error: string | null): string | null {
  if (error !== null) return `board not read since ${board.read_at}: ${error}`;
  const line = board.problems.find((problem) => problem.startsWith(CARDS_PROBLEM));
  return line === undefined ? null : `cards not read: ${line.slice(CARDS_PROBLEM.length).trim()}`;
}

/**
 * Moves a selection by one vim key: `j` down, `k` up, `g` first,
 * `G` last. The result stays inside the list, and any other key
 * leaves the selection where it is.
 */
export function moveStageSelection(index: number, key: string, length: number): number {
  if (length <= 0) return 0;
  const at = Math.min(Math.max(index, 0), length - 1);
  const moved = key === "j" ? at + 1 : key === "k" ? at - 1 : key === "g" ? 0 : key === "G" ? length - 1 : at;
  return Math.min(Math.max(moved, 0), length - 1);
}

/**
 * Returns a card's detail lines, each cut to `width` or 40 columns,
 * whichever is less, so none wraps on a phone.
 */
export function drawStageDetail(card: StageCard, stage: StageName, width: number, cut: Cut): string[] {
  const columns = Math.min(width, PHONE_COLUMNS);
  return [`${card.key} ${card.title}`, `stage: ${stage}`, `next: ${card.next}`].map((line) => cut(line, columns));
}
