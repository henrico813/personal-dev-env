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
import { PHONE_COLUMNS } from "./queue.ts";

/** The last option of the choice list, which opens a text box. */
const TYPE_OWN = "Type an answer";

/** The list's key row. */
export const LIST_KEYS = "j/k pick  Enter answer  ?  Esc";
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
  /** The questions that wait, as of the last refresh. */
  questions: Question[];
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
  const view: AnswerListView = { questions: [], selected: 0, empty: null, note: null };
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
  view.questions = listVisibleQuestions(state);
  view.empty = describeNoQuestions(state);
  const place = view.questions.findIndex((question) => formatQuestionId(question) === pickedId);
  const lastPlace = Math.max(view.questions.length - 1, 0);
  view.selected = place >= 0 ? place : Math.min(view.selected, lastPlace);
}

/**
 * Returns the screen that stands in for the list when no question
 * waits, wrapped at `width` or 40 columns, whichever is less. It gives
 * `reason`, such as `No questions wait`, names `/q` and ends with the
 * keys.
 */
export function drawEmptyList(reason: string, width: number, paint: Paint): string[] {
  const columns = Math.min(width, PHONE_COLUMNS);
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
  return wrapWords(note.text, Math.min(width, PHONE_COLUMNS), "").map((line) => paint(note.kind, line));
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
