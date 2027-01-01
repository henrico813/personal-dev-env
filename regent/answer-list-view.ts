/**
 * The state of the `/q` wait list and the steps of one pick, apart from
 * Pi. It holds the waits the list shows and which row is picked, takes
 * both again from each board read, and shows the list again after each
 * pick until the user closes it. Enter answers a card or session
 * question, or goes to a session's tab, and `x` ends a flag wait. It
 * imports nothing from Pi at run time, so `node --test` runs its tests.
 * Start with `answerFromList`.
 */
import { END_REASON, findFlagSession, findGoTarget, type ActResult, listWaitScreens, type PickedAnswer, type SaveOutcome, type WaitScreen } from "./answers.ts";
import { type BoardState, describeNoBoard, findUnreadReason, isWaitHidden, type Paint, type Question, type SessionQuestion, type Wait } from "./board.ts";
import type { ColorKind } from "./colors.ts";
import { wrapWords } from "./help.ts";
import { LIST_COLUMNS } from "./queue.ts";
import { drawSearchLine, makeSearch, matchesSearch, type SearchState } from "./question-search.ts";

/** The last option of the choice list, which opens a text box. */
const TYPE_OWN = "Type an answer";

/** The key row while the search line takes keys. */
const SEARCH_KEYS = "Enter keep  Esc clear";
const EMPTY_KEYS = "? help  Esc close";

/** What `/q` says when the wait list is empty, the words of `hub waiting`. */
const NOTHING_WAITS = "Nothing waits on you";

/** What the screens ask of the rest of the extension. */
export interface AnswerActions {
  /** Saves the answer, sends the answer message, and asks for a read. */
  saveAndTellHub(question: Question, pick: PickedAnswer): Promise<SaveOutcome>;
  /** Saves a session question's answer with `hub answer --wait`, sends the answer message, and asks for a read. */
  saveSessionAndTellHub(question: SessionQuestion, pick: PickedAnswer): Promise<SaveOutcome>;
  /** Runs the hub command of `key` on `wait`, hides a wait it ended, and asks for a read when the result says so. */
  runWaitKey(wait: Wait, key: string): Promise<ActResult>;
  /** Asks for a board read now. */
  readBoardNow(): void;
  /** Prints a command's help into the chat, such as `q` for `/q --help`. */
  showHelp(command: string): void;
}

/** What the last pick left to say, with its color. */
export interface ListNote {
  text: string;
  /** Red for an answer that was not saved, yellow for one saved with a warning. */
  kind: ColorKind;
}

/** What the list shows between board reads. */
export interface AnswerListView {
  /** The waits that match the search, as of the last refresh. */
  waits: WaitScreen[];
  /** Every wait, as of the last refresh. */
  all: WaitScreen[];
  /** The search line, which `refreshListView` filters `waits` by. */
  search: SearchState;
  /** The place of the picked row in `waits`. */
  selected: number;
  /** The first row of the picked wait's text that shows, which J and K move. */
  textTop: number;
  /** What the screen says in place of the rows, such as `Nothing waits on you`, or null when a wait is listed. */
  empty: string | null;
  /** Shown above the list until the next key, or null. */
  note: ListNote | null;
}

/** `open` is Enter on the picked row, and `end` is `x` on a flag wait. */
export interface ListPick {
  screen: WaitScreen;
  action: "open" | "end";
}

/** The list screen and Pi's dialogs, which tests replace. */
export interface AnswerListScreens {
  /** Shows the list until the user picks a wait, or closes it, which gives null. */
  pickWait(view: AnswerListView): Promise<ListPick | null>;
  /** Asks for one of `options`, and gives undefined on Esc. */
  select(title: string, options: string[]): Promise<string | undefined>;
  /** Asks for a line of text, and gives undefined on Esc. */
  input(title: string, placeholder: string): Promise<string | undefined>;
  /** Asks Yes or No. */
  confirm(title: string, message: string): Promise<boolean>;
}

/** The answer actions the list runs, which tests replace. */
export type ListActions = Pick<AnswerActions, "saveAndTellHub" | "saveSessionAndTellHub" | "runWaitKey">;

/**
 * Shows the list, acts on the wait the user picks, and shows the list
 * again, until the user closes it. A cancel and a failed save go back
 * to the list too. Each pass takes the waits again from `state`, since
 * a wait ended elsewhere fails when acted on.
 */
export async function answerFromList(state: BoardState, screens: AnswerListScreens, actions: ListActions): Promise<void> {
  const view = makeListView(state);
  let pick = await screens.pickWait(view);
  while (pick !== null) {
    view.note = await actOnPick(pick, screens, actions);
    refreshListView(view, state);
    pick = await screens.pickWait(view);
  }
}

/**
 * Returns a view of the waits now, with the first row picked. When the
 * questions or the waits went unread, its note says why.
 */
export function makeListView(state: BoardState): AnswerListView {
  const view: AnswerListView = { waits: [], all: [], search: makeSearch(), selected: 0, textTop: 0, empty: null, note: null };
  refreshListView(view, state);
  const unread = state.last === null ? null : findUnreadReason(state.last);
  if (unread !== null && view.empty === null) view.note = { text: unread, kind: "problem" };
  return view;
}

/**
 * Takes the waits again from `state`. The picked row stays on its wait
 * when the list changed around it, so Enter opens the wait the user was
 * on. When that wait is gone, the row in its place is picked.
 */
export function refreshListView(view: AnswerListView, state: BoardState): void {
  const pickedId = view.waits[view.selected]?.wait.id ?? null;
  const board = state.last;
  view.all = board === null ? [] : listWaitScreens(board, (wait) => isWaitHidden(state, wait));
  view.waits = view.all.filter((screen) => matchesSearch(searchFields(screen), view.search.query));
  view.empty = describeEmptyList(state, view.all.length);
  const place = view.waits.findIndex((screen) => screen.wait.id === pickedId);
  const lastPlace = Math.max(view.waits.length - 1, 0);
  view.selected = place >= 0 ? place : Math.min(view.selected, lastPlace);
  if (place < 0) view.textTop = 0;
}

/** Returns why the list has no row, or null when a wait is listed. */
function describeEmptyList(state: BoardState, count: number): string | null {
  if (state.last === null) return describeNoBoard(state);
  if (count > 0) return null;
  return findUnreadReason(state.last) ?? NOTHING_WAITS;
}

/** Returns the text a search looks in: the card key, the session, the titles and the text. */
export function searchFields(screen: WaitScreen): string[] {
  if (screen.kind === "question") {
    const question = screen.question;
    return [question.key, question.card_title, question.title, ...question.text];
  }
  if (screen.kind === "session_question") return [screen.question.session, screen.question.title, ...screen.question.text];
  return [screen.wait.kind, screen.wait.text, screen.wait.card ?? "", screen.wait.session ?? ""];
}

/** Moves the picked row by `step`, wrapping at the ends. */
export function moveSelection(view: AnswerListView, step: number): void {
  const count = view.waits.length;
  if (count > 0) view.selected = (view.selected + step + count) % count;
  view.textTop = 0;
}

/** Scrolls the picked wait's text by `step` rows; drawing stops it at the ends. */
export function scrollText(view: AnswerListView, step: number): void {
  view.textTop = Math.max(0, view.textTop + step);
}

/**
 * Draws the list on at most `rows` rows and `width` or 100 columns,
 * whichever is less: a heading such as `Waits 2 of 5`, the search line,
 * a few rows of name and title, a rule, the picked wait's full text,
 * and the keys. The text gives up rows first when the screen is short.
 */
export function drawWaitList(view: AnswerListView, width: number, rows: number, paint: Paint): string[] {
  const columns = Math.min(width, LIST_COLUMNS);
  const total = view.all.length;
  const count = view.waits.length === total ? `${total}` : `${view.waits.length} of ${total}`;
  const searchLine = drawSearchLine(view.search);
  const top = [paint("works", `Waits ${count}`), ...(searchLine === null ? [] : [paint("works", searchLine)])];
  const picked = view.waits[view.selected];
  const keys = paint("quiet", view.search.typing ? SEARCH_KEYS : describeListKeys(picked));
  const rule = picked === undefined ? [] : [paint("quiet", "-".repeat(columns))];
  const body = picked === undefined ? [] : drawWaitText(picked, columns);
  const listRoom = Math.max(1, Math.min(LIST_ROWS, rows - top.length - 1 - rule.length - Math.min(body.length, 1)));
  const list = view.waits.length === 0 ? ["No wait matches"] : drawRows(view, listRoom, columns, paint);
  const textRoom = Math.max(0, rows - top.length - list.length - rule.length - 1);
  const text = cutText(body, textRoom, view);
  // Blank rows keep the height fixed; Pi leaves a stale row above a list that shrinks.
  const pad = Array.from({ length: Math.max(0, textRoom - text.length) }, () => "");
  return [...top, ...list, ...rule, ...text, ...pad, keys];
}

/**
 * Returns the key row for the picked wait. Enter names what it does, and
 * `x` shows only on a flag wait. A row such as an approval, which no key
 * acts on, offers no Enter.
 */
function describeListKeys(picked: WaitScreen | undefined): string {
  const enter = picked === undefined ? null : describeEnter(picked);
  const end = picked !== undefined && findFlagSession(picked.wait) !== null ? ["x end"] : [];
  return ["j/k", "/ search", ...(enter === null ? [] : [enter]), ...end, "?", "Esc"].join("  ");
}

/** Returns what Enter does on `screen`, such as `Enter tab`, or null when it does nothing. */
function describeEnter(screen: WaitScreen): string | null {
  if (screen.kind !== "other") return "Enter answer";
  return findGoTarget(screen.wait) === null ? null : "Enter tab";
}

/**
 * Keeps `room` rows of `body` from `view.textTop`, which it stops at the
 * last page. When it cuts, the last row says how many rows are below,
 * or above on the last page, such as `↓ 4 more  J K`.
 */
function cutText(body: string[], room: number, view: AnswerListView): string[] {
  if (body.length <= room) return body;
  if (room < 1) return [];
  const shown = room - 1;
  view.textTop = Math.min(view.textTop, body.length - shown);
  const below = body.length - view.textTop - shown;
  const marker = below > 0 ? `↓ ${below} more  J K` : `↑ ${view.textTop} above  J K`;
  return [...body.slice(view.textTop, view.textTop + shown), marker];
}

/** Rows of the wait list that show at once. */
const LIST_ROWS = 5;

/** Rows under the rule that show at the least: the title, a row of text and the `↓ more` marker. */
const MIN_TEXT_ROWS = 3;

/**
 * Returns the rows /q needs to show up to 5 waits and the start of the
 * picked one's text: 11 on a plain list of 5 or more, 12 with a search
 * line. A screen grows past half the pane to fit them.
 */
export function countNeededRows(view: AnswerListView): number {
  const searchRows = drawSearchLine(view.search) === null ? 0 : 1;
  const listRows = Math.max(1, Math.min(LIST_ROWS, view.waits.length));
  return 1 + searchRows + listRows + 1 + MIN_TEXT_ROWS + 1;
}

/**
 * Draws up to `room` rows around the picked one, as `> NAME title` with
 * the name in magenta. The name is a card key, a session, or for any
 * other wait its kind, such as `tab docs-fix needs the API key`.
 */
function drawRows(view: AnswerListView, room: number, columns: number, paint: Paint): string[] {
  const first = Math.max(0, Math.min(view.selected - room + 1, view.waits.length - room));
  return view.waits.slice(first, first + room).map((screen, place) => {
    const mark = first + place === view.selected ? "> " : "  ";
    const { name, title } = nameRow(screen);
    return `${mark}${paint("waits", name)} ${cutTo(title, columns - mark.length - name.length - 1)}`;
  });
}

/** Returns the name and title of a wait's row. */
function nameRow(screen: WaitScreen): { name: string; title: string } {
  if (screen.kind === "question") return { name: screen.question.key, title: screen.question.title };
  if (screen.kind === "session_question") return { name: screen.question.session, title: screen.question.title };
  const owner = screen.wait.session ?? screen.wait.card;
  return { name: screen.wait.kind, title: owner === null ? screen.wait.text : `${owner} ${screen.wait.text}` };
}

/**
 * Wraps the picked wait's text. A question shows its title, paragraphs
 * and choices. Any other wait shows its owner, its text and what acts
 * on it, such as `pde-pr-approve 0d4c1c57b6` for an approval.
 */
function drawWaitText(screen: WaitScreen, columns: number): string[] {
  const wrap = (paragraph: string): string[] => wrapWords(paragraph, columns, "");
  if (screen.kind === "other") {
    const { wait } = screen;
    const owner = wait.session ?? wait.card;
    // A gone session's flag wait has `hub unflag` in place of `go <name>`.
    const gone = wait.answer_with.startsWith("hub unflag") ? ["session gone"] : [];
    const detail = screen.detail === null ? [] : [screen.detail];
    return [...(owner === null ? [] : [owner]), wait.text, ...gone, ...detail].flatMap(wrap);
  }
  const question = screen.question;
  const choices = question.choices.map((choice) => {
    const rec = choice.label === question.recommended ? " (Recommended)" : "";
    return `${choice.label} ${choice.text}${rec}`;
  });
  const why = [question.recommended, question.recommended_why].filter(Boolean).join(", ");
  const recommended = why === "" ? [] : [`Recommended: ${why}`];
  const ifNoReply = question.if_no_reply === null ? [] : [`If no reply: ${question.if_no_reply}`];
  return [question.title, ...question.text, ...recommended, ...choices, ...ifNoReply].flatMap(wrap);
}

/** Cuts `text` to `columns` characters, ending with `~` when cut. */
function cutTo(text: string, columns: number): string {
  return text.length <= columns ? text : `${text.slice(0, Math.max(0, columns - 1))}~`;
}

/**
 * Returns the screen that stands in for the list when no wait is
 * listed, wrapped at `width` or 100 columns, whichever is less. It
 * gives `reason`, such as `Nothing waits on you`, and ends with the keys.
 */
export function drawEmptyList(reason: string, width: number, paint: Paint): string[] {
  const columns = Math.min(width, LIST_COLUMNS);
  const keys = wrapWords(EMPTY_KEYS, columns, "").map((line) => paint("quiet", line));
  return [...wrapWords(reason, columns, ""), ...keys];
}

/**
 * Returns the note of the last pick, or no line without one. It wraps
 * as `drawEmptyList` does, so the user reads a whole note.
 */
export function drawListNote(view: AnswerListView, width: number, paint: Paint): string[] {
  const note = view.note;
  if (note === null) return [];
  return wrapWords(note.text, Math.min(width, LIST_COLUMNS), "").map((line) => paint(note.kind, line));
}

/** Answers a question, goes to a tab, or ends a flag wait, and returns what the list says after. */
async function actOnPick(pick: ListPick, screens: AnswerListScreens, actions: ListActions): Promise<ListNote | null> {
  const { screen } = pick;
  if (screen.kind === "question") {
    return answerQuestion(screen.question.key, screen.question, screens, (answer) => actions.saveAndTellHub(screen.question, answer));
  }
  if (screen.kind === "session_question") {
    return answerQuestion(screen.question.session, screen.question, screens, (answer) => actions.saveSessionAndTellHub(screen.question, answer));
  }
  const flagged = findFlagSession(screen.wait);
  if (pick.action === "end" && flagged !== null) {
    // The wait log keeps the end for good, so the user sees the command first.
    const command = `hub unflag ${flagged} --why "${END_REASON}"`;
    if (!(await screens.confirm(`End ${flagged}'s wait?`, command))) return null;
    return describeActResult(await actions.runWaitKey(screen.wait, "x"));
  }
  if (pick.action === "open" && findGoTarget(screen.wait) !== null) {
    return describeActResult(await actions.runWaitKey(screen.wait, "g"));
  }
  return null;
}

/** Returns the line a hub command left, red when it failed, or null when it printed nothing. */
function describeActResult(result: ActResult): ListNote | null {
  if (!result.ok) return { text: result.line, kind: "problem" };
  return result.line === "" ? null : { text: result.line, kind: "quiet" };
}

/**
 * Asks for an answer to `question`, shows it for a confirm and saves it.
 * `asker` is the card key or the session. Returns what the list says
 * after, or null after a plain save or a cancel.
 */
async function answerQuestion(
  asker: string,
  question: Question | SessionQuestion,
  screens: AnswerListScreens,
  save: (pick: PickedAnswer) => Promise<SaveOutcome>,
): Promise<ListNote | null> {
  const pick = await pickAnswer(asker, question, screens);
  if (pick === null) return null;
  const answer = pick.kind === "choice" ? `${pick.choice.label}: ${pick.choice.text}` : pick.text;
  // Text meant for the chat can land in the answer box, so show it first.
  if (!(await screens.confirm(`Save for ${asker}?`, `${question.title}\n${answer}`))) return null;
  const outcome = await save(pick);
  if (outcome.kind === "kept") return { text: `not saved: ${outcome.reason}`, kind: "problem" };
  if (outcome.kind === "saved-with-note") return { text: outcome.note, kind: "held" };
  return null;
}

/** Asks for one of the question's choices, or a typed answer. */
async function pickAnswer(asker: string, question: Question | SessionQuestion, screens: AnswerListScreens): Promise<PickedAnswer | null> {
  const title = `${asker}: ${question.title}`;
  const options = question.choices.map((choice) => `${choice.label}. ${choice.text}`);
  const picked = options.length === 0 ? TYPE_OWN : await screens.select(title, [...options, TYPE_OWN]);
  if (picked === undefined) return null;
  const choice = question.choices[options.indexOf(picked)];
  if (choice !== undefined) return { kind: "choice", choice };
  const text = (await screens.input(title, "Your answer"))?.trim() ?? "";
  return text === "" ? null : { kind: "typed", text };
}
