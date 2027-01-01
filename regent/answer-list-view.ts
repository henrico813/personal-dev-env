/**
 * The state of the `/qq` answer list and the steps of one answer, apart
 * from Pi. It holds which questions the list shows and which row is
 * picked, takes both again from each board read, and shows the list
 * again after each answer until the user closes it. It imports nothing
 * from Pi at run time, so `node --test` runs its tests. Start with
 * `answerFromList`.
 */
import type { PickedAnswer, SaveOutcome } from "./answers.ts";
import { type BoardState, describeNoQuestions, formatQuestionId, listVisibleQuestions, type Paint, type Question } from "./board.ts";
import type { ColorKind } from "./colors.ts";
import { wrapWords } from "./help.ts";
import { LIST_COLUMNS } from "./queue.ts";
import { drawSearchLine, makeSearch, matchesSearch, type SearchState } from "./question-search.ts";

/** The last option of the choice list, which opens a text box. */
const TYPE_OWN = "Type an answer";

/** The list's key row. */
const LIST_KEYS = "j/k  / search  Enter open  ?  Esc";

/** The key row while the search line takes keys. */
const SEARCH_KEYS = "Enter keep  Esc clear";
const EMPTY_KEYS = "? help  Esc close";

/** Tabs, reviews and approvals wait in `/q` and never in this list. */
const OTHER_WAITS = "/q shows the other waits";

/** What the last save left to say, with its color. */
export interface ListNote {
  text: string;
  /** Red for an answer that was not saved, yellow for one saved with a warning. */
  kind: ColorKind;
}

/** What the list shows between board reads. */
export interface AnswerListView {
  /** The questions that wait and match the search, as of the last refresh. */
  questions: Question[];
  /** Every question that waits, as of the last refresh. */
  all: Question[];
  /** The search line, which `refreshListView` filters `questions` by. */
  search: SearchState;
  /** The place of the picked row in `questions`. */
  selected: number;
  /** What the screen says in place of the rows, such as `No questions wait`, or null when a question waits. */
  empty: string | null;
  /** Shown above the list until the next key, or null. */
  note: ListNote | null;
}

/** The list screen and Pi's dialogs, which tests replace. */
export interface AnswerListScreens {
  /** Shows the list until the user picks a question, or closes it, which gives null. */
  pickQuestion(view: AnswerListView): Promise<Question | null>;
  /** Asks for one of `options`, and gives undefined on Esc. */
  select(title: string, options: string[]): Promise<string | undefined>;
  /** Asks for a line of text, and gives undefined on Esc. */
  input(title: string, placeholder: string): Promise<string | undefined>;
  /** Asks Yes or No. */
  confirm(title: string, message: string): Promise<boolean>;
}

/** Saves an answer and says what reached the card, as `saveAndTellHub` of the answer actions does. */
export type SaveAnswer = (question: Question, pick: PickedAnswer) => Promise<SaveOutcome>;

/**
 * Shows the list, saves an answer to the question the user picks, and
 * shows the list again, until the user closes it. A cancel and a failed
 * save go back to the list too. Each pass takes the questions again
 * from `state`, since the row of a question answered elsewhere fails at
 * save.
 */
export async function answerFromList(state: BoardState, screens: AnswerListScreens, save: SaveAnswer): Promise<void> {
  const view = makeListView(state);
  let question = await screens.pickQuestion(view);
  while (question !== null) {
    view.note = await answerQuestion(question, screens, save);
    refreshListView(view, state);
    question = await screens.pickQuestion(view);
  }
}

/** Returns a view of the questions that wait now, with the first row picked. */
export function makeListView(state: BoardState): AnswerListView {
  const view: AnswerListView = { questions: [], all: [], search: makeSearch(), selected: 0, empty: null, note: null };
  refreshListView(view, state);
  return view;
}

/**
 * Takes the questions again from `state`. The picked row stays on its
 * question when the list changed around it, so Enter opens the question
 * the user was on. When that question is gone, the row in its place is
 * picked.
 */
export function refreshListView(view: AnswerListView, state: BoardState): void {
  const picked = view.questions[view.selected];
  const pickedId = picked === undefined ? null : formatQuestionId(picked);
  view.all = listVisibleQuestions(state);
  view.questions = view.all.filter((question) => matchesSearch(searchFields(question), view.search.query));
  view.empty = describeNoQuestions(state);
  const place = view.questions.findIndex((question) => formatQuestionId(question) === pickedId);
  const lastPlace = Math.max(view.questions.length - 1, 0);
  view.selected = place >= 0 ? place : Math.min(view.selected, lastPlace);
}

/** Returns the text a search looks in: the card key, the title and the question's text. */
export function searchFields(question: Question): string[] {
  return [question.key, question.card_title, question.title, ...question.text];
}

/** Moves the picked row by `step`, wrapping at the ends. */
export function moveSelection(view: AnswerListView, step: number): void {
  const count = view.questions.length;
  if (count > 0) view.selected = (view.selected + step + count) % count;
}

/**
 * Draws the list on at most `rows` rows and `width` or 100 columns,
 * whichever is less: a heading such as `Questions 2 of 5`, the search
 * line, a few rows of key and title, a rule, the picked question's
 * full text, and the keys. The text gives up rows first when the
 * screen is short.
 */
export function drawQuestionList(view: AnswerListView, width: number, rows: number, paint: Paint): string[] {
  const columns = Math.min(width, LIST_COLUMNS);
  const total = view.all.length;
  const count = view.questions.length === total ? `${total}` : `${view.questions.length} of ${total}`;
  const searchLine = drawSearchLine(view.search);
  const top = [paint("works", `Questions ${count}`), ...(searchLine === null ? [] : [paint("works", searchLine)])];
  const keys = paint("quiet", view.search.typing ? SEARCH_KEYS : LIST_KEYS);
  const picked = view.questions[view.selected];
  const body = picked === undefined ? [] : [paint("quiet", "-".repeat(columns)), ...drawQuestionText(picked, columns)];
  const listRoom = Math.max(1, Math.min(LIST_ROWS, rows - top.length - 1 - Math.min(body.length, 2)));
  const list = view.questions.length === 0 ? ["No question matches"] : drawRows(view, listRoom, columns, paint);
  const textRoom = Math.max(0, rows - top.length - list.length - 1);
  return [...top, ...list, ...cutText(body, textRoom), keys];
}

/** Keeps `room` rows of `body`; when it cuts, the last row says how many rows it cut. */
function cutText(body: string[], room: number): string[] {
  if (body.length <= room) return body;
  const kept = body.slice(0, Math.max(0, room - 1));
  return [...kept, `↓ ${body.length - kept.length} more`];
}

/** Rows of the question list that show at once. */
const LIST_ROWS = 5;

/** Rows under the rule that show at the least: the title, a row of text and the `↓ more` marker. */
const MIN_TEXT_ROWS = 3;

/**
 * Returns the rows /qq needs to show up to 5 questions and the start
 * of the picked one's text: 11 on a plain list of 5 or more, 12 with a
 * search line. A screen grows past half the pane to fit them.
 */
export function countNeededRows(view: AnswerListView): number {
  const searchRows = drawSearchLine(view.search) === null ? 0 : 1;
  const listRows = Math.max(1, Math.min(LIST_ROWS, view.questions.length));
  return 1 + searchRows + listRows + 1 + MIN_TEXT_ROWS + 1;
}

/** Draws up to `room` rows around the picked one, as `> KEY title` with the key in magenta. */
function drawRows(view: AnswerListView, room: number, columns: number, paint: Paint): string[] {
  const first = Math.max(0, Math.min(view.selected - room + 1, view.questions.length - room));
  return view.questions.slice(first, first + room).map((question, place) => {
    const mark = first + place === view.selected ? "> " : "  ";
    const title = cutTo(question.title, columns - mark.length - question.key.length - 1);
    return `${mark}${paint("waits", question.key)} ${title}`;
  });
}

/** Wraps the question's paragraphs and its choices, so the list shows the whole question. */
function drawQuestionText(question: Question, columns: number): string[] {
  const choices = question.choices.map((choice) => {
    const rec = choice.label === question.recommended ? " (Recommended)" : "";
    return `${choice.label} ${choice.text}${rec}`;
  });
  return [question.title, ...question.text, ...choices].flatMap((paragraph) => wrapWords(paragraph, columns, ""));
}

/** Cuts `text` to `columns` characters, ending with `~` when cut. */
function cutTo(text: string, columns: number): string {
  return text.length <= columns ? text : `${text.slice(0, Math.max(0, columns - 1))}~`;
}

/**
 * Returns the screen that stands in for the list when no question
 * waits, wrapped at `width` or 100 columns, whichever is less. It gives
 * `reason`, such as `No questions wait`, names `/q` and ends with the
 * keys.
 */
export function drawEmptyList(reason: string, width: number, paint: Paint): string[] {
  const columns = Math.min(width, LIST_COLUMNS);
  const keys = wrapWords(EMPTY_KEYS, columns, "").map((line) => paint("quiet", line));
  return [...wrapWords(reason, columns, ""), ...wrapWords(OTHER_WAITS, columns, ""), ...keys];
}

/**
 * Returns the note of the last save, or no line without one. It wraps
 * as `drawEmptyList` does, so the user reads a whole note.
 */
export function drawListNote(view: AnswerListView, width: number, paint: Paint): string[] {
  const note = view.note;
  if (note === null) return [];
  return wrapWords(note.text, Math.min(width, LIST_COLUMNS), "").map((line) => paint(note.kind, line));
}

/**
 * Asks for an answer to `question`, shows it for a confirm and saves it.
 * Returns what the list says after, or null after a plain save or a
 * cancel.
 */
async function answerQuestion(question: Question, screens: AnswerListScreens, save: SaveAnswer): Promise<ListNote | null> {
  const pick = await pickAnswer(question, screens);
  if (pick === null) return null;
  const answer = pick.kind === "choice" ? `${pick.choice.label}: ${pick.choice.text}` : pick.text;
  // Text meant for the chat can land in the answer box, so show it first.
  if (!(await screens.confirm(`Save for ${question.key}?`, `${question.title}\n${answer}`))) return null;
  const outcome = await save(question, pick);
  if (outcome.kind === "kept") return { text: `not saved: ${outcome.reason}`, kind: "problem" };
  if (outcome.kind === "saved-with-note") return { text: outcome.note, kind: "held" };
  return null;
}

/** Asks for one of the question's choices, or a typed answer. */
async function pickAnswer(question: Question, screens: AnswerListScreens): Promise<PickedAnswer | null> {
  const title = `${question.key}: ${question.title}`;
  const options = question.choices.map((choice) => `${choice.label}. ${choice.text}`);
  const picked = options.length === 0 ? TYPE_OWN : await screens.select(title, [...options, TYPE_OWN]);
  if (picked === undefined) return null;
  const choice = question.choices[options.indexOf(picked)];
  if (choice !== undefined) return { kind: "choice", choice };
  const text = (await screens.input(title, "Your answer"))?.trim() ?? "";
  return text === "" ? null : { kind: "typed", text };
}
