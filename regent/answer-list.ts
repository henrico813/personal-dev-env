/**
 * The /qq answer list. The user picks a waiting question from a list of
 * card keys and titles, picks a choice or types an answer, and confirms
 * before it saves. The list then shows again, until Esc closes it, and
 * follows each board read while it is open. With no question it says so
 * and stays open. Its state and the steps of one answer are in
 * answer-list-view.ts, where tests reach them. Start with
 * `openAnswerList`.
 */
import { type ExtensionCommandContext, getSelectListTheme } from "@earendil-works/pi-coding-agent";
import { decodeKittyPrintable, Key, matchesKey, SelectList, truncateToWidth } from "@earendil-works/pi-tui";
import { type AnswerListView, answerFromList, drawEmptyList, drawListNote, LIST_KEYS, refreshListView } from "./answer-list-view.ts";
import type { AnswerActions } from "./answer-screen.ts";
import type { BoardState, Question } from "./board.ts";
import { paint } from "./colors.ts";

/** Rows of the question list, so the picked row stays on a phone screen. */
const LIST_ROWS = 5;

/** Sent to the list as the Down and Up arrow codes, so j and k wrap at the ends as the arrows do. */
const ARROW_FOR_KEY = new Map([
  ["j", "\x1b[B"],
  ["k", "\x1b[A"],
]);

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
  await answerFromList(state, screens, (question, pick) => actions.saveAndTellHub(question, pick));
}

/**
 * Shows the questions as card key and title, a few rows at a time, or
 * why none shows. It redraws from each board read while it is open.
 * Enter resolves with the picked question, Esc with null, and `?` with
 * null after it prints the help.
 */
async function showQuestionList(
  ctx: ExtensionCommandContext,
  state: BoardState,
  view: AnswerListView,
  actions: AnswerActions,
): Promise<Question | null> {
  try {
    return await ctx.ui.custom<Question | null>((tui, theme, _keybindings, done) => {
      let list = makeSelectList(view, done);
      state.screen = {
        refresh(): void {
          refreshListView(view, state);
          list = makeSelectList(view, done);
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
          const heading = theme.fg("accent", `Waiting questions (${view.questions.length})`);
          // Plain lines, not a Container of Text parts, so no padding
          // rows push the last rows off a phone screen.
          return [...note, heading, ...list.render(width), paint("quiet", LIST_KEYS)].map(cut);
        },
        invalidate(): void {},
        handleInput(data: string): void {
          const key = decodeKittyPrintable(data) ?? data;
          view.note = null;
          // The list would hide help printed into the chat, so `?` closes it first.
          if (key === "?") {
            done(null);
            actions.showHelp("qq");
          } else if (matchesKey(data, Key.escape)) {
            // Pi may hold the first Esc as a possible sequence start,
            // so close here instead of relying on the list's cancel.
            done(null);
          } else {
            list.handleInput(ARROW_FOR_KEY.get(key) ?? data);
          }
          tui.requestRender();
        },
      };
    });
  } finally {
    // A screen left here would take every later read's refresh.
    state.screen = null;
  }
}

/** Returns Pi's list of the view's questions, on the view's picked row. Enter calls `done` with the picked question. */
function makeSelectList(view: AnswerListView, done: (picked: Question | null) => void): SelectList {
  const items = view.questions.map((question, place) => ({
    value: String(place),
    label: `${question.key} ${question.title}`,
  }));
  const list = new SelectList(items, Math.min(items.length, LIST_ROWS), getSelectListTheme());
  list.setSelectedIndex(view.selected);
  list.onSelectionChange = (item) => {
    view.selected = Number(item.value);
  };
  list.onSelect = (item) => done(view.questions[Number(item.value)] ?? null);
  list.onCancel = () => done(null);
  return list;
}
