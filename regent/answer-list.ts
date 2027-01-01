/**
 * The /q wait list. The user picks a wait from a list of card keys,
 * sessions and kinds, which `/` searches. On a question they pick a
 * choice or type an answer, and confirm before it saves. Enter on a tab
 * goes to it, and `x` ends a flag wait. The list then shows again, until
 * Esc closes it, and follows each board read while it is open. With no
 * wait it says so and stays open. Its state and the steps of one pick
 * are in answer-list-view.ts, where tests reach them. Start with
 * `openAnswerList`.
 */
import type { ExtensionAPI, ExtensionCommandContext } from "@earendil-works/pi-coding-agent";
import { decodeKittyPrintable, Key, matchesKey, Text, truncateToWidth } from "@earendil-works/pi-tui";
import { type AnswerActions, type AnswerListView, answerFromList, countNeededRows, drawEmptyList, drawListNote, drawWaitList, type ListPick, moveSelection, refreshListView, scrollText } from "./answer-list-view.ts";
import { ANSWER_MESSAGE_TYPE, type AnswerDetails, findFlagSession } from "./answers.ts";
import type { BoardState } from "./board.ts";
import { BOTTOM_GROWING, countHalfRows } from "./answer-layout.ts";
import { paint } from "./colors.ts";
import { typeIntoSearch } from "./question-search.ts";

/** Lists the waits and acts on each one picked, until the user closes the list. */
export async function openAnswerList(
  ctx: ExtensionCommandContext,
  state: BoardState,
  actions: AnswerActions,
): Promise<void> {
  const screens = {
    pickWait: (view: AnswerListView) => showWaitList(ctx, state, view, actions),
    select: (title: string, options: string[]) => ctx.ui.select(title, options),
    input: (title: string, placeholder: string) => ctx.ui.input(title, placeholder),
    confirm: (title: string, message: string) => ctx.ui.confirm(title, message),
  };
  await answerFromList(state, screens, actions);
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
 * Shows the waits by name and title, with the picked one's full text
 * under them, in the bottom half of the pane. `/` searches the list. It
 * redraws from each board read while it is open. Enter or `x` resolves
 * with the pick, Esc with null after it clears any search, and `?` with
 * null after it prints the help.
 */
async function showWaitList(
  ctx: ExtensionCommandContext,
  state: BoardState,
  view: AnswerListView,
  actions: AnswerActions,
): Promise<ListPick | null> {
  try {
    return await ctx.ui.custom<ListPick | null>((tui, _theme, _keybindings, done) => {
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
          // Half the pane, or more when 5 waits and two rows of text need it.
          const terminalRows = tui.terminal.rows;
          // A note takes rows of its own, so 5 waits still fit under it.
          const wanted = Math.max(countHalfRows(terminalRows), countNeededRows(view) + note.length);
          const rows = Math.max(1, Math.min(terminalRows, wanted) - note.length);
          return [...note, ...drawWaitList(view, width, rows, paint)].map(cut);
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

/** Moves, picks, searches, reads the board again, shows help or closes. Esc clears a kept search before it closes. */
function handleListKey(view: AnswerListView, state: BoardState, data: string, done: (pick: ListPick | null) => void, actions: AnswerActions): void {
  const key = decodeKittyPrintable(data) ?? data;
  const picked = view.waits[view.selected];
  if (key === "?") {
    // The list would hide help printed into the chat, so `?` closes it first.
    done(null);
    actions.showHelp("q");
  } else if (key === "/") {
    view.search.typing = true;
  } else if (key === "r") {
    actions.readBoardNow();
  } else if (key === "J") {
    scrollText(view, 1);
  } else if (key === "K") {
    scrollText(view, -1);
  } else if (matchesKey(data, Key.escape) && view.search.query !== "") {
    clearListSearch(view, state);
  } else if (matchesKey(data, Key.escape)) {
    done(null);
  } else if (matchesKey(data, Key.enter)) {
    if (picked !== undefined) done({ screen: picked, action: "open" });
  } else if (key === "x") {
    if (picked !== undefined && findFlagSession(picked.wait) !== null) done({ screen: picked, action: "end" });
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

/** Drops the search and shows every wait again, still on the picked one. */
function clearListSearch(view: AnswerListView, state: BoardState): void {
  view.search.query = "";
  refreshListView(view, state);
}
