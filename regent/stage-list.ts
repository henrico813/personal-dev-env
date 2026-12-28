/**
 * The `/qr` and `/ql` card lists, one stage at a time. It reads the
 * stage's cards with `card list` and each card's newest next step,
 * holds the vim move, and draws a card's detail. `/qt` reads the todo
 * cards from one `hub board --json --todo` reply and starts one with
 * `hub start`, after a confirm line. It imports nothing from Pi at run
 * time, so `node --test` runs its tests. Start with `readStageCards`,
 * and for `/qt` with `pressTodoKey` and `drawTodoScreen`.
 */
import { type ActResult, type CardRow, type Cut, type Exec, readErrorLine } from "./board.ts";
import { wrapWords } from "./help.ts";
import { QUEUE_COLUMNS, isRecord, parseReply, readNextStep } from "./queue.ts";

/** A card stage a queue screen lists. */
export type StageName = "active" | "in-review" | "todo";

/** One card of a stage, with its newest next step. */
export interface StageCard {
  key: string;
  title: string;
  next: string;
}

/** A stage read: the cards in list order, or why none were read. */
export interface StageRead {
  cards: StageCard[];
  error: string | null;
}

/** A read of the todo cards, as hub's rows in reply order or why none were read. */
export interface TodoRead {
  cards: CardRow[];
  error: string | null;
}

/** The confirm line's card, project and model. Enter starts exactly these, in the run the model was read in. */
export interface TodoConfirm {
  kind: "confirm";
  key: string;
  project: string;
  model: string;
  run: string;
  /** When the line first showed, in the clock's milliseconds. */
  shownAt: number;
}

/** What `/qt` shows, one of the list, a card's detail, the wait for the model, the confirm line and a running start. */
export type TodoView =
  | { kind: "list" }
  | { kind: "detail" }
  | { kind: "reading"; key: string }
  | TodoConfirm
  | { kind: "starting"; key: string };

/** The `/qt` screen. `pressTodoKey` changes it in place, and `drawTodoScreen` draws it. */
export interface TodoScreen {
  cards: CardRow[];
  selected: number;
  view: TodoView;
  /** The last start's line or a refusal, shown on the list until the next key. */
  note: string | null;
  /** The run folder both hub calls name, or null when none is known. */
  run: string | null;
}

/** What the caller does after a key, which is to keep the screen, close it, or close it and print the help. */
export type TodoOutcome = "stay" | "close" | "help";

/** Each `card` read takes well under a second; this allows for a slow vault. */
const READ_TIMEOUT_MS = 30_000;

/** Rows of the todo list, so the key hints stay on a 16-line phone screen. */
const TODO_ROWS = 3;

/** Short readiness labels for a list row. Any other word shows as hub printed it. */
const READINESS_LABELS = new Map([
  ["ready", "rdy"],
  ["waiting_on", "wait"],
  ["needs_criteria", "crit"],
]);

const LIST_HINT = "j/k g/G  Enter details  s start  ?  Esc";
const DETAIL_HINT = "s start  Esc back";
const CONFIRM_KEYS = "Enter / Esc";
const NO_RUN = "no run folder; set HUB_RUN or run hub next --run DIR";

/**
 * How long the confirm line must show before Enter starts the card,
 * the wait hub's board uses, so an Enter typed ahead starts nothing.
 */
export const CONFIRM_WAIT_MS = 1000;

/** A board read has taken up to 63 s; this allows about three times that. */
const BOARD_TIMEOUT_MS = 180_000;

/** A dry run asks the routing script for the model, which can take a minute. */
const PREVIEW_TIMEOUT_MS = 120_000;

/** A start writes the handoff, moves the card and opens the worker's tab. */
const START_TIMEOUT_MS = 180_000;

/**
 * Reads the cards of `stage`, each with its newest next step, in
 * `card list` order. A failed list read gives no cards and the reason.
 */
export async function readStageCards(exec: Exec, stage: StageName): Promise<StageRead> {
  const listed = parseReply(await exec("card", ["list", "--stage", stage, "--json"], { timeout: READ_TIMEOUT_MS }));
  if (!listed.ok || !Array.isArray(listed.value)) {
    return { cards: [], error: listed.ok ? "no card list" : listed.reason };
  }
  const cards = listed.value.flatMap((card) =>
    isRecord(card) && typeof card.key === "string"
      ? [{ key: card.key, title: typeof card.title === "string" ? card.title : "" }]
      : [],
  );
  const nextSteps = await Promise.all(cards.map((card) => readNextStep(exec, card.key)));
  return {
    cards: cards.map((card, place) => ({ ...card, next: nextSteps[place] ?? "no next step" })),
    error: null,
  };
}

/**
 * Reads every todo card from one `hub board --json --todo` reply, in
 * hub's order, which puts ready cards first. A failed or malformed
 * reply gives no cards and the reason.
 */
export async function readTodoCards(exec: Exec): Promise<TodoRead> {
  const reply = parseReply(await exec("hub", ["board", "--json", "--todo"], { timeout: BOARD_TIMEOUT_MS }));
  if (!reply.ok) return { cards: [], error: reply.reason };
  const rows = isRecord(reply.value) ? reply.value.cards : undefined;
  if (!Array.isArray(rows)) return { cards: [], error: "bad reply: no field cards" };
  // Hub builds every row from one type, so one bad row means its version differs.
  if (!rows.every(isCardRow)) return { cards: [], error: "bad reply: bad field cards" };
  return { cards: rows.filter((row) => row.stage === "todo"), error: null };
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
  const reply = parseReply(dryRun);
  const value = reply.ok ? reply.value : null;
  const field = isRecord(value) ? value.model : null;
  const model = typeof field === "string" ? field : "";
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
export function makeTodoScreen(cards: CardRow[], run: string | null): TodoScreen {
  return { cards, selected: 0, view: { kind: "list" }, note: null, run };
}

/**
 * Acts on one key of `/qt`, named `enter`, `escape` or its character,
 * and calls `redraw` after each change. Only `enter` on a confirm line
 * that `readClock` says has shown for `CONFIRM_WAIT_MS` starts a card,
 * and it starts the card and model that line shows.
 */
export async function pressTodoKey(
  screen: TodoScreen,
  key: string,
  exec: Exec,
  redraw: () => void,
  readClock: () => number = Date.now,
): Promise<TodoOutcome> {
  const view = screen.view;
  // A start is running, so no key acts and a second Enter cannot start the card again.
  if (view.kind === "starting") return "stay";
  screen.note = null;
  if (view.kind === "confirm") {
    const isEnter = key === "enter";
    const hasWaited = readClock() - view.shownAt >= CONFIRM_WAIT_MS;
    if (isEnter && hasWaited) await startConfirmedCard(screen, view, exec, redraw);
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
  const columns = Math.min(width, QUEUE_COLUMNS);
  const view = screen.view;
  if (view.kind === "confirm") return drawConfirm(view, columns, cut);
  if (view.kind === "reading") return [...wrapWords(`reading the model for ${view.key}...`, columns, ""), cut("Esc cancel", columns)];
  if (view.kind === "starting") return wrapWords(`starting ${view.key}...`, columns, "");
  const note = screen.note === null ? [] : wrapWords(screen.note, columns, "");
  const card = screen.cards[screen.selected];
  if (card === undefined) return [cut("no todo cards", columns), ...note, cut("Esc close", columns)];
  if (view.kind === "detail") return [...drawTodoDetail(card, columns, cut), cut(DETAIL_HINT, columns)];
  const lastStart = Math.max(screen.cards.length - TODO_ROWS, 0);
  const first = Math.min(Math.max(screen.selected - 1, 0), lastStart);
  const rows = screen.cards
    .slice(first, first + TODO_ROWS)
    .map((row, place) => cut(drawTodoRow(row, first + place === screen.selected), columns));
  const heading = cut(`Todo ${screen.selected + 1} of ${screen.cards.length}`, columns);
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
  let note = result.line;
  if (result.reread) {
    const read = await readTodoCards(exec);
    if (read.error === null) {
      screen.cards = read.cards;
      screen.selected = moveStageSelection(screen.selected, "", read.cards.length);
    } else {
      note = `${result.line}; cards not read: ${read.error}`;
    }
  }
  screen.view = { kind: "list" };
  screen.note = note;
}

/** Returns the confirm line, on one line when it fits, else wrapped with `Enter / Esc` alone at the end. */
function drawConfirm(confirm: TodoConfirm, columns: number, cut: Cut): string[] {
  const question = `Start ${confirm.key} in ${confirm.project} on ${confirm.model}?`;
  const whole = `${question} ${CONFIRM_KEYS}`;
  if (whole.length <= columns) return [whole];
  return [...wrapWords(question, columns, ""), cut(CONFIRM_KEYS, columns)];
}

/** Returns one list row, such as `> rdy  DEMO-12 Faster search` for the selected card. */
function drawTodoRow(card: CardRow, isSelected: boolean): string {
  const label = READINESS_LABELS.get(card.readiness) ?? card.readiness;
  return `${isSelected ? ">" : " "} ${label.padEnd(4)} ${card.key} ${card.title}`;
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

/** Returns whether `value` has every field of a board card row. */
function isCardRow(value: unknown): value is CardRow {
  if (!isRecord(value)) return false;
  const texts = [value.key, value.project, value.title, value.stage, value.readiness, value.next];
  const optionalTexts = [value.waiting_on, value.next_detail, value.work_summary];
  const hasTexts = texts.every((field) => typeof field === "string");
  const hasOptionalTexts = optionalTexts.every((field) => field === null || typeof field === "string");
  const hasOwnerFlag = typeof value.needs_owner === "boolean";
  return hasTexts && hasOptionalTexts && hasOwnerFlag;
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
  const columns = Math.min(width, QUEUE_COLUMNS);
  return [`${card.key} ${card.title}`, `stage: ${stage}`, `next: ${card.next}`].map((line) => cut(line, columns));
}
