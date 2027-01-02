/**
 * The /q answer list. The user picks a waiting question from a list of
 * card keys or session names and titles, which `/` searches, picks a choice or types an answer, and confirms
 * before it saves. The list then shows again, until Esc closes it, and
 * follows each board read while it is open. With no question it says so
 * and stays open. Its state and the steps of one answer are in
 * answer-list-view.ts, where tests reach them. Start with
 * `openAnswerList`.
 */
import type { ExtensionAPI, ExtensionCommandContext } from "@earendil-works/pi-coding-agent";
import { decodeKittyPrintable, Key, matchesKey, Text, truncateToWidth } from "@earendil-works/pi-tui";
import { type AnswerListView, answerFromList, countNeededRows, drawEmptyList, drawListNote, drawQuestionList } from "./answer-list-view.ts";
import { type ListedQuestion, moveSelection, refreshListView, saveByKind } from "./answer-list-view.ts";
import { ANSWER_MESSAGE_TYPE, type AnswerDetails, type PickedAnswer, type SaveOutcome } from "./answers.ts";
import type { BoardState, Question, SessionQuestion } from "./board.ts";
import { BOTTOM_GROWING, countHalfRows } from "./answer-layout.ts";
import { paint } from "./colors.ts";
import { typeIntoSearch } from "./question-search.ts";

/** What the list asks of the rest of the extension. */
export interface AnswerActions {
  /** Saves a card question's answer, sends the answer message once it is saved, and asks for a read. */
  saveAndTellHub(question: Question, pick: PickedAnswer): Promise<SaveOutcome>;
  /** Saves a session question's answer with `hub answer --wait`, sends the answer message once it is saved, and asks for a read. */
  saveSessionAndTellHub(question: SessionQuestion, pick: PickedAnswer): Promise<SaveOutcome>;
  /** Prints a command's help into the chat, such as `q` for `/q --help`. */
  showHelp(command: string): void;
}

/** Lists the waiting questions and saves an answer to each one picked, until the user closes the list. */
export async function openAnswerList(
  ctx: ExtensionCommandContext,
  state: BoardState,
  actions: AnswerActions,
): Promise<void> {
  const screens = {
    pickQuestion: (view: AnswerListView) => showQuestionList(ctx, state, view, actions),
    select: (title: string, options: string[]) => ctx.ui.select(title, options),
    input: (title: string, placeholder: string) => ctx.ui.input(title, placeholder),
    confirm: (title: string, message: string) => ctx.ui.confirm(title, message),
  };
  const save = saveByKind({
    card: (question, pick) => actions.saveAndTellHub(question, pick),
    session: (question, pick) => actions.saveSessionAndTellHub(question, pick),
  });
  await answerFromList(state, screens, save);
}

/** Draws the answer message in chat as one answer line. */
export function registerAnswerLine(pi: ExtensionAPI): void {
  pi.registerMessageRenderer<AnswerDetails>(ANSWER_MESSAGE_TYPE, (message) => {
    const details = message.details;
    if (details === undefined) return undefined;
    const line = `answered '${details.title}' (${details.key}): ${details.label ?? details.text}`;
    const note = details.note === null ? "" : `\n${paint("held", details.note)}`;
    return new Text(line + note, 0, 0);
  });
}

/**
 * Shows the questions as card key or session name and title, with the
 * picked one's full text under them. The list sits at the bottom of the
 * pane and grows past half to show 5 questions. `/` searches the list.
 * It redraws from each board read while it is open. Enter resolves with
 * the picked question, Esc with null after it clears any search, and
 * `?` with null after it prints the help.
 */
async function showQuestionList(
  ctx: ExtensionCommandContext,
  state: BoardState,
  view: AnswerListView,
  actions: AnswerActions,
): Promise<ListedQuestion | null> {
  try {
    return await ctx.ui.custom<ListedQuestion | null>((tui, _theme, _keybindings, done) => {
      state.screen = {
        refresh(): void {
          refreshListView(view, state);
          tui.requestRender();
        },
      };
      return {
        render: (width: number): string[] => {
          // A note can hold wide characters, which its wrap counts as one column each, and Pi can stop on a line wider than the screen.
          const cut = (line: string) => truncateToWidth(line, width, "~");
          // The note comes first, so a short screen cuts the keys and never the note.
          const note = drawListNote(view, width, paint);
          if (view.empty !== null) return [...note, ...drawEmptyList(view.empty, width, paint)].map(cut);
          // Half the pane, or more when 5 questions and two rows of text need it.
          const terminalRows = tui.terminal.rows;
          // A save note takes rows of its own, so 5 questions still fit under it.
          const wanted = Math.max(countHalfRows(terminalRows), countNeededRows(view) + note.length);
          const rows = Math.max(1, Math.min(terminalRows, wanted) - note.length);
          return [...note, ...drawQuestionList(view, width, rows, paint)].map(cut);
        },
        invalidate(): void {},
        handleInput(data: string): void {
          view.note = null;
          if (view.search.typing) typeListSearch(view, state, data);
          else handleListKey(view, state, data, done, actions);
          tui.requestRender();
        },
      };
    }, BOTTOM_GROWING);
  } finally {
    // A screen left here would take every later read's refresh.
    state.screen = null;
  }
}

/** Moves, opens, searches, shows help or closes. Esc clears a kept search before it closes. */
function handleListKey(view: AnswerListView, state: BoardState, data: string, done: (picked: ListedQuestion | null) => void, actions: AnswerActions): void {
  const key = decodeKittyPrintable(data) ?? data;
  if (key === "?") {
    // The list would hide help printed into the chat, so `?` closes it first.
    done(null);
    actions.showHelp("q");
  } else if (key === "/") {
    view.search.typing = true;
  } else if (matchesKey(data, Key.escape) && view.search.query !== "") {
    clearListSearch(view, state);
  } else if (matchesKey(data, Key.escape)) {
    done(null);
  } else if (matchesKey(data, Key.enter)) {
    const picked = view.questions[view.selected];
    if (picked !== undefined) done(picked);
  } else if (key === "j" || matchesKey(data, Key.down)) {
    moveSelection(view, 1);
  } else if (key === "k" || matchesKey(data, Key.up)) {
    moveSelection(view, -1);
  }
}

/** Types one key into the search line and filters the list again. */
function typeListSearch(view: AnswerListView, state: BoardState, data: string): void {
  const key = decodeKittyPrintable(data) ?? data;
  if (matchesKey(data, Key.enter)) typeIntoSearch(view.search, "enter");
  else if (matchesKey(data, Key.escape)) typeIntoSearch(view.search, "escape");
  else if (matchesKey(data, Key.backspace)) typeIntoSearch(view.search, "backspace");
  else if (key.length === 1 && key >= " ") typeIntoSearch(view.search, key);
  else return;
  refreshListView(view, state);
  // A new query starts on its first match, not on the row kept by refreshListView.
  view.selected = 0;
}

/** Drops the search and shows every question again, still on the picked one. */
function clearListSearch(view: AnswerListView, state: BoardState): void {
  view.search.query = "";
  refreshListView(view, state);
}
