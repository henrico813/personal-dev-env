/**
 * The /q answer screen. It shows one waiting question at a time, labels
 * each choice with the key that picks it, and asks for a confirm before
 * it saves. It covers the whole terminal, as the tree screen does, so a
 * phone shows the whole question. Start with `openAnswerScreen`.
 */
import type { ExtensionAPI, ExtensionCommandContext, Theme } from "@earendil-works/pi-coding-agent";
import { type Component, type Focusable, decodeKittyPrintable, Input, Key, matchesKey } from "@earendil-works/pi-tui";
import { Text, type TUI, truncateToWidth, visibleWidth, wrapTextWithAnsi } from "@earendil-works/pi-tui";
import { ANSWER_MESSAGE_TYPE, type AnswerDetails, findChoiceByKey } from "./answers.ts";
import type { PickedAnswer, SaveOutcome } from "./answers.ts";
import { type BoardState, describeNoQuestions, listVisibleQuestions, type Question } from "./board.ts";
import { layOutAnswer } from "./answer-layout.ts";
import { type ColorKind, paint } from "./colors.ts";

/** What the screens ask of the rest of the extension. */
export interface AnswerActions {
  /** Saves the answer, sends the answer message, and asks for a read. */
  saveAndTellHub(question: Question, pick: PickedAnswer): Promise<SaveOutcome>;
  /** Asks for a board read now. */
  readBoardNow(): void;
  /** Prints a command's help into the chat, such as `q` for `/q --help`. */
  showHelp(command: string): void;
}

/** Where the screen is in one question's answer. */
type Mode = "choices" | "typing" | "confirm" | "saving";

/**
 * Opens the answer screen on the newest question, or shows a notice
 * when the board is not read yet or no question waits. Resolves when
 * the screen closes.
 */
export async function openAnswerScreen(
  ctx: ExtensionCommandContext,
  state: BoardState,
  actions: AnswerActions,
): Promise<void> {
  const notice = describeNoQuestions(state);
  if (notice !== null) {
    ctx.ui.notify(notice, "info");
    return;
  }
  const closing = await ctx.ui.custom<string | null>((tui, theme, _keybindings, done) => {
    const listQuestions = (): Question[] => listVisibleQuestions(state);
    const screen = new AnswerScreen(listQuestions, actions, tui, theme, done);
    state.screen = screen;
    return screen;
  }, {
    overlay: true,
    overlayOptions: { anchor: "top-left", width: "100%", maxHeight: "100%", margin: 0 },
  });
  state.screen = null;
  if (closing !== null) ctx.ui.notify(closing, "info");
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

/** The component `ctx.ui.custom()` shows for /q. */
class AnswerScreen implements Component, Focusable {
  private questions: Question[];
  private readonly listQuestions: () => Question[];
  private readonly actions: AnswerActions;
  private readonly tui: TUI;
  private readonly theme: Theme;
  private readonly done: (closing: string | null) => void;
  private readonly input = new Input();
  private index = 0;
  private scroll = 0;
  private mode: Mode = "choices";
  private pick: PickedAnswer | null = null;
  /** One line for the last row in place of the keys, such as an error. */
  private status = "";
  /** The color of `status`, red for a failed save and yellow for a note. */
  private statusKind: ColorKind = "quiet";
  private hasFocus = false;
  private closed = false;

  constructor(listQuestions: () => Question[], actions: AnswerActions, tui: TUI, theme: Theme, done: (closing: string | null) => void) {
    this.listQuestions = listQuestions;
    this.questions = listQuestions();
    this.actions = actions;
    this.tui = tui;
    this.theme = theme;
    this.done = done;
    this.input.onSubmit = (value) => {
      // `hub answer` refuses an empty answer, so Enter waits for text.
      if (value.trim() !== "") this.choosePick({ kind: "typed", text: value.trim() });
    };
    this.input.onEscape = () => {
      this.mode = "choices";
    };
  }

  /** Passed on to the text box, so Pi places the cursor in it. */
  get focused(): boolean {
    return this.hasFocus;
  }

  set focused(value: boolean) {
    this.hasFocus = value;
    this.input.focused = value;
  }

  /** Returns the screen's rows, each no wider than `width`. */
  render(width: number): string[] {
    const question = this.questions[this.index];
    if (question === undefined) return [];
    // Read on each draw, since the phone's keyboard changes the row count while the screen is open.
    const screenRows = this.tui.terminal.rows;
    const top = [this.drawHeading(question, width), ...this.drawTitle(question, width)];
    const text = this.wrapText(question, width);
    const scrolls = text.length > screenRows - top.length - this.drawBottom(question, width, false).length;
    const bottom = this.drawBottom(question, width, scrolls);
    const layout = layOutAnswer({ top, text, bottom }, this.scroll, screenRows);
    this.scroll = layout.scroll;
    return layout.rows;
  }

  /** Draws the choices, If no reply, the text box when typing, and the keys row. */
  private drawBottom(question: Question, width: number, scrolls: boolean): string[] {
    const rows: string[] = [];
    for (const choice of question.choices) {
      const rec = choice.label === question.recommended ? " (rec)" : "";
      rows.push(...wrapIndented(choice.label.toLowerCase(), choice.text + rec, width));
    }
    if (question.if_no_reply !== null) {
      rows.push(...wrapTextWithAnsi(`If no reply: ${question.if_no_reply}`, width));
    }
    if (this.mode === "typing") rows.push(...this.input.render(width));
    const kind = this.mode !== "saving" && this.status !== "" ? this.statusKind : "quiet";
    rows.push(...wrapTextWithAnsi(paint(kind, this.describeKeys(question, scrolls)), width));
    return rows;
  }

  /**
   * Handles one key. A letter or digit picks, Enter picks the recommended
   * choice or saves a pick, j and k scroll, t types, n and p move, and Esc goes back.
   */
  handleInput(data: string): void {
    if (this.mode === "typing") this.input.handleInput(data);
    else if (this.mode === "confirm") this.handleConfirmKey(data);
    else if (this.mode === "choices") this.handleChoiceKey(data);
    this.tui.requestRender();
  }

  invalidate(): void {
    this.input.invalidate();
  }

  /**
   * Takes the questions of the newest read. The place stays on the same
   * question. When that question is gone, someone answered it
   * elsewhere, and the screen says so.
   */
  refresh(): void {
    // Swapping the list during a save could show the wrong question,
    // so `savePick` refreshes when it ends.
    if (this.mode === "saving") return;
    const current = this.questions[this.index];
    const questions = this.listQuestions();
    this.questions = questions;
    const kept = questions.findIndex(
      (question) => question.key === current?.key && question.card_number === current.card_number,
    );
    if (kept >= 0) {
      this.index = kept;
    } else if (current !== undefined) {
      this.showQuestion(Math.min(this.index, questions.length - 1));
      this.setStatus(`'${current.title}' was answered elsewhere`, "quiet");
    }
    // The last row's message, such as a save's note, goes out as the closing notice.
    if (questions.length === 0) this.closeOnce(this.status === "" ? "No questions wait" : this.status);
    this.tui.requestRender();
  }

  /** Draws the card key and title, cut with `~`, and the place, such as `1 of 24`. */
  private drawHeading(question: Question, width: number): string {
    const place = `${this.index + 1} of ${this.questions.length}`;
    const room = Math.max(0, width - place.length - 2);
    const card = truncateToWidth(`${question.key} ${question.card_title}`, room, "~");
    const gap = " ".repeat(Math.max(1, width - visibleWidth(card) - place.length));
    return truncateToWidth(card + gap + place, width);
  }

  /** Draws the whole title in bold. */
  private drawTitle(question: Question, width: number): string[] {
    return wrapTextWithAnsi(question.title, width).map((row) => this.theme.bold(row));
  }

  /** Wraps the question's paragraphs and its Recommended line, which scroll. */
  private wrapText(question: Question, width: number): string[] {
    const why = [question.recommended, question.recommended_why].filter(Boolean).join(", ");
    const paragraphs = why === "" ? question.text : [...question.text, `Recommended: ${why}`];
    return paragraphs.flatMap((paragraph) => wrapTextWithAnsi(paragraph, width));
  }

  /** Returns the last row, which says what to press now; `scrolls` adds the scroll keys. */
  private describeKeys(question: Question, scrolls: boolean): string {
    if (this.mode === "saving") return "Saving...";
    if (this.status !== "") return this.status;
    if (this.mode === "typing") return "Enter next  Esc back";
    if (this.mode === "confirm" && this.pick !== null) {
      const answer = this.pick.kind === "choice" ? `${this.pick.choice.label}: ${this.pick.choice.text}` : this.pick.text;
      return `Save ${answer}? Enter saves, Esc goes back`;
    }
    const labels = question.choices.map((choice) => choice.label.toLowerCase()).join(" ");
    const rec = question.recommended === null ? "" : "  Enter rec";
    // Four choices with every key fit 40 columns, as `a b c d  Enter rec  n p  t type  ?  Esc`; the scroll keys `jk` may wrap it.
    const scroll = scrolls ? "jk " : "";
    return `${labels}${rec}  ${scroll}n p  t type  ?  Esc`;
  }

  /** Picks a choice, starts typing, moves, or closes. */
  private handleChoiceKey(data: string): void {
    const question = this.questions[this.index];
    if (question === undefined) return;
    this.setStatus("", "quiet");
    const key = readPrintableKey(data);
    // A choice label wins over the keys below, so a choice N stays pickable.
    const choice = key === null ? null : findChoiceByKey(question, key);
    if (choice !== null) return this.choosePick({ kind: "choice", choice });
    if (matchesKey(data, Key.enter)) return this.chooseRecommended(question);
    if (matchesKey(data, Key.escape)) return this.closeOnce(null);
    if (key === "k" || matchesKey(data, Key.up)) this.scroll = Math.max(0, this.scroll - 1);
    else if (key === "j" || matchesKey(data, Key.down)) this.scroll += 1;
    else if (key === "n" || matchesKey(data, Key.right)) this.showQuestion(this.index + 1);
    else if (key === "p" || matchesKey(data, Key.left)) this.showQuestion(this.index - 1);
    else if (key === "t") this.startTyping();
    else if (key === "r") this.actions.readBoardNow();
    else if (key === "?") this.closeWithHelp();
  }

  /** Saves on Enter, or drops the pick on Esc. */
  private handleConfirmKey(data: string): void {
    if (matchesKey(data, Key.enter)) void this.savePick();
    else if (matchesKey(data, Key.escape)) {
      this.pick = null;
      this.mode = "choices";
    }
  }

  /** Closes the screen and prints its help, which the screen would hide. */
  private closeWithHelp(): void {
    this.closeOnce(null);
    this.actions.showHelp("q");
  }

  /** Closes the screen once, even when a read and a key both ask. */
  private closeOnce(closing: string | null): void {
    if (this.closed) return;
    this.closed = true;
    this.done(closing);
  }

  private chooseRecommended(question: Question): void {
    const choice = question.choices.find((option) => option.label === question.recommended);
    if (choice === undefined) this.setStatus("no recommended choice; press a letter", "quiet");
    else this.choosePick({ kind: "choice", choice });
  }

  private choosePick(pick: PickedAnswer): void {
    this.pick = pick;
    this.mode = "confirm";
    this.setStatus("", "quiet");
  }

  private setStatus(text: string, kind: ColorKind): void {
    this.status = text;
    this.statusKind = kind;
  }

  private startTyping(): void {
    this.input.setValue("");
    this.mode = "typing";
  }

  /** Moves to the question at `index`, if there is one, with no pick. */
  private showQuestion(index: number): void {
    if (index < 0 || index >= this.questions.length) return;
    this.index = index;
    this.scroll = 0;
    this.pick = null;
    this.mode = "choices";
  }

  /**
   * Saves the pick once. A saved question leaves the screen; a kept one
   * stays with the reason on the last row.
   */
  private async savePick(): Promise<void> {
    const question = this.questions[this.index];
    const pick = this.pick;
    if (question === undefined || pick === null) return;
    this.mode = "saving";
    this.tui.requestRender();
    try {
      this.showOutcome(question, await this.actions.saveAndTellHub(question, pick));
    } catch (error) {
      this.setStatus(`save failed: ${String(error)}; press r`, "problem");
    } finally {
      // A screen left in "saving" ignores every key, Esc included.
      this.pick = null;
      this.mode = "choices";
      this.refresh();
    }
  }

  /** Drops a saved question from the list, or says why it was kept. */
  private showOutcome(question: Question, outcome: SaveOutcome): void {
    if (outcome.kind === "kept") {
      this.setStatus(`not saved: ${outcome.reason}; press r`, "problem");
      return;
    }
    this.questions = this.questions.filter((other) => other !== question);
    this.index = Math.min(this.index, Math.max(0, this.questions.length - 1));
    this.scroll = 0;
    this.setStatus(outcome.kind === "saved-with-note" ? outcome.note : "", "held");
  }
}

/** Returns the printable character a key sends, such as `a`, or null. */
function readPrintableKey(data: string): string | null {
  const kitty = decodeKittyPrintable(data);
  if (kitty !== undefined) return kitty;
  return data.length === 1 && data >= " " ? data : null;
}

/** Wraps `text` after a label, with later rows under the text. */
function wrapIndented(label: string, text: string, width: number): string[] {
  const indent = Math.min(label.length + 2, Math.max(1, width - 1));
  const rows = wrapTextWithAnsi(text, Math.max(1, width - indent));
  return rows.map((row, place) => (place === 0 ? label.padEnd(indent) : " ".repeat(indent)) + row);
}
