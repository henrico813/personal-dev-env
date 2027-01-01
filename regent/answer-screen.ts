/**
 * The /q screen. It shows one wait of the wait list at a time. On a
 * card or session question it labels each choice with the key that
 * picks it and asks for a confirm before it saves. On any other wait it
 * shows the wait and the key or command that acts on it, such as `g`
 * for a session's tab. `/` searches the waits. It takes the bottom half
 * of the pane, as /qq does. It replaces the input box
 * through `ctx.ui.custom()` until the user closes it, or until Enter on
 * a proposal wait closes it to open /qg. Start with `openAnswerScreen`.
 */
import type { ExtensionAPI, ExtensionCommandContext, Theme } from "@earendil-works/pi-coding-agent";
import { type Component, type Focusable, decodeKittyPrintable, Input, Key, matchesKey } from "@earendil-works/pi-tui";
import { Text, type TUI, truncateToWidth, visibleWidth, wrapTextWithAnsi } from "@earendil-works/pi-tui";
import { ANSWER_MESSAGE_TYPE, type ActResult, type AnswerDetails, drawWait, END_REASON, findChoiceByKey, findFlagSession } from "./answers.ts";
import { findProposalToOpen } from "./answers.ts";
import { listWaitScreens, type PickedAnswer, type SaveOutcome, type WaitScreen } from "./answers.ts";
import { type BoardState, describeNoBoard, findUnreadReason, isWaitHidden, type Question } from "./board.ts";
import type { SessionQuestion, Wait } from "./board.ts";
import { BOTTOM_HALF, countHalfRows, layOutAnswer } from "./answer-layout.ts";
import { type ColorKind, paint } from "./colors.ts";
import { searchFields } from "./answer-list-view.ts";
import { drawSearchLine, makeSearch, matchesSearch, typeIntoSearch } from "./question-search.ts";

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

/** A card or session question's screen, which takes choices. */
type QuestionScreen = Exclude<WaitScreen, { kind: "other" }>;

/** The screen of a wait that is not a question, which takes `g` or `x`. */
type OtherScreen = Extract<WaitScreen, { kind: "other" }>;

/**
 * Where the screen is in one wait. `ending` shows the `hub unflag`
 * line that `x` runs on Enter, and `saving` waits for a hub command.
 */
type Mode = "choices" | "typing" | "confirm" | "ending" | "saving";

/** How /q closed, with a notice for the chat or with the proposal to open in /qg. */
type AnswerClosing = { kind: "notice"; text: string | null } | { kind: "proposal"; id: string };

/**
 * Opens the screen on the first wait of the wait list, or shows a notice
 * when the board is not read yet or nothing waits. When the questions or
 * the wait list went unread, the first screen's last row says why.
 * Resolves when the screen closes, with the ID of the proposal to open
 * in /qg, or null.
 */
export async function openAnswerScreen(
  ctx: ExtensionCommandContext,
  state: BoardState,
  actions: AnswerActions,
): Promise<string | null> {
  const board = state.last;
  if (board === null) {
    ctx.ui.notify(describeNoBoard(state), "info");
    return null;
  }
  const listScreens = (): WaitScreen[] => listWaitScreens(state.last ?? board, (wait) => isWaitHidden(state, wait));
  const unread = findUnreadReason(board);
  if (listScreens().length === 0) {
    ctx.ui.notify(unread ?? NOTHING_WAITS, "info");
    return null;
  }
  const closing = await ctx.ui.custom<AnswerClosing>((tui, theme, _keybindings, done) => {
    const screen = new AnswerScreen(listScreens, actions, tui, theme, done);
    if (unread !== null) screen.showProblem(unread);
    state.screen = screen;
    return screen;
  }, BOTTOM_HALF);
  state.screen = null;
  if (closing.kind === "proposal") return closing.id;
  if (closing.text !== null) ctx.ui.notify(closing.text, "info");
  return null;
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

/** What `/q` says when the wait list is empty, the words of `hub waiting`. */
const NOTHING_WAITS = "Nothing waits on you";

/** The component `ctx.ui.custom()` shows for /q. */
class AnswerScreen implements Component, Focusable {
  private screens: WaitScreen[];
  private readonly listScreens: () => WaitScreen[];
  private readonly actions: AnswerActions;
  private readonly tui: TUI;
  private readonly theme: Theme;
  private readonly done: (closing: AnswerClosing) => void;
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
  /** The search line; `screens` holds only the waits that match it. */
  private readonly search = makeSearch();

  constructor(listScreens: () => WaitScreen[], actions: AnswerActions, tui: TUI, theme: Theme, done: (closing: AnswerClosing) => void) {
    this.listScreens = listScreens;
    this.screens = listScreens();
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

  /** Shows `text` in red on the last row until the next key. */
  showProblem(text: string): void {
    this.setStatus(text, "problem");
  }

  /** Returns the screen's rows, each no wider than `width`. */
  render(width: number): string[] {
    const screen = this.screens[this.index];
    const searchLine = drawSearchLine(this.search);
    const searchRows = searchLine === null ? [] : [paint("works", truncateToWidth(searchLine, width))];
    if (screen === undefined) return [...searchRows, "No wait matches", paint("quiet", "Esc clears the search")];
    if (screen.kind === "other") return fitRows([...searchRows, ...this.drawOtherWait(screen, width)], countHalfRows(this.tui.terminal.rows));
    const question = screen.question;
    // Read on each draw, since the phone's keyboard changes the row count while the screen is open.
    const screenRows = countHalfRows(this.tui.terminal.rows);
    const top = [this.drawHeading(screen, width), ...this.drawTitle(question, width)];
    const text = this.wrapText(question, width);
    const scrolls = text.length > screenRows - top.length - this.drawBottom(question, width, false, searchRows).length;
    const bottom = this.drawBottom(question, width, scrolls, searchRows);
    const layout = layOutAnswer({ top, text, bottom }, this.scroll, screenRows);
    this.scroll = layout.scroll;
    return layout.rows;
  }

  /** Draws the choices, If no reply, the text box when typing, and the keys row. */
  private drawBottom(question: Question | SessionQuestion, width: number, scrolls: boolean, searchRows: string[]): string[] {
    const rows: string[] = [];
    for (const choice of question.choices) {
      const rec = choice.label === question.recommended ? " (rec)" : "";
      rows.push(...wrapIndented(choice.label.toLowerCase(), choice.text + rec, width));
    }
    if (question.if_no_reply !== null) {
      rows.push(...wrapTextWithAnsi(`If no reply: ${question.if_no_reply}`, width));
    }
    if (this.mode === "typing") rows.push(...this.input.render(width));
    // The search line sits just over the keys, since a short screen cuts rows from the top first.
    rows.push(...searchRows);
    const kind = this.mode !== "saving" && this.status !== "" ? this.statusKind : "quiet";
    rows.push(...wrapTextWithAnsi(paint(kind, this.describeKeys(question, scrolls)), width));
    return rows;
  }

  /**
   * Handles one key. On a question a letter or digit picks, Enter picks
   * the recommended choice or saves a pick, j and k scroll, and t types.
   * On another wait g goes to its tab and x ends it after Enter, and
   * Enter on a proposal wait closes the screen to open /qg. h and l
   * move, and Esc goes back.
   */
  handleInput(data: string): void {
    if (this.search.typing) this.typeSearch(data);
    else if (this.mode === "typing") this.input.handleInput(data);
    else if (this.mode === "confirm") this.handleConfirmKey(data);
    else if (this.mode === "ending") this.handleEndKey(data);
    else if (this.mode === "choices") this.handleChoiceKey(data);
    this.tui.requestRender();
  }

  invalidate(): void {
    this.input.invalidate();
  }

  /**
   * Takes the waits of the newest read. The place stays on the same
   * wait. When that wait is gone, it was answered or ended elsewhere,
   * and the screen says so.
   */
  refresh(): void {
    // Swapping the list during a save could show the wrong wait,
    // so `savePick` and `runKey` refresh when they end.
    if (this.mode === "saving") return;
    const current = this.screens[this.index];
    const every = this.listScreens();
    const screens = this.filterScreens(every);
    this.screens = screens;
    const kept = screens.findIndex((screen) => screen.wait.id === current?.wait.id);
    if (kept >= 0) {
      this.index = kept;
    } else if (current === undefined) {
      // A search that matched nothing left no place, so a new match starts at the first.
      this.showWait(0);
    } else if (screens.length > 0) {
      this.showWait(Math.min(this.index, screens.length - 1));
      this.setStatus(`'${describeScreen(current)}' no longer waits`, "quiet");
    }
    // The last row's message, such as a save's note, goes out as the closing notice.
    if (every.length === 0) this.closeOnce(this.status === "" ? NOTHING_WAITS : this.status);
    this.tui.requestRender();
  }

  /** Keeps the waits of `screens` that match the search. */
  private filterScreens(screens: WaitScreen[]): WaitScreen[] {
    return screens.filter((screen) => matchesSearch(screenFields(screen), this.search.query));
  }

  /** Drops the search and stays on the wait the user was on. */
  private clearSearch(): void {
    const current = this.screens[this.index];
    typeIntoSearch(this.search, "escape");
    this.screens = this.listScreens();
    const kept = this.screens.findIndex((screen) => screen.wait.id === current?.wait.id);
    this.showWait(Math.max(0, kept));
  }

  /** Types one key into the search line and shows the first wait that matches. */
  private typeSearch(data: string): void {
    const key = readPrintableKey(data);
    if (matchesKey(data, Key.enter)) typeIntoSearch(this.search, "enter");
    else if (matchesKey(data, Key.escape)) typeIntoSearch(this.search, "escape");
    else if (matchesKey(data, Key.backspace)) typeIntoSearch(this.search, "backspace");
    else if (key !== null) typeIntoSearch(this.search, key);
    else return;
    this.screens = this.filterScreens(this.listScreens());
    this.showWait(0);
  }

  /**
   * Draws a wait that is not a question. Its last row is the keys, a
   * status, `Working...` while a command runs, or in `ending` mode the
   * `hub unflag` line with `Enter / Esc` under it.
   */
  private drawOtherWait(screen: OtherScreen, width: number): string[] {
    const place = { index: this.index, total: this.screens.length };
    // `drawWait` ends with the keys row, which the mode or a status replaces.
    const rows = drawWait(screen, place, width, new Date());
    const keys = rows.pop() ?? "";
    const flagged = findFlagSession(screen.wait);
    if (this.mode === "ending" && flagged !== null) {
      const command = `hub unflag ${flagged} --why "${END_REASON}"`;
      return [...rows, ...wrapTextWithAnsi(command, width), "Enter / Esc"];
    }
    const hasStatus = this.mode !== "saving" && this.status !== "";
    const last = this.mode === "saving" ? "Working..." : hasStatus ? this.status : keys;
    return [...rows, ...wrapTextWithAnsi(paint(hasStatus ? this.statusKind : "quiet", last), width)];
  }

  /**
   * Draws the card key and title or the session's name, then `· held`
   * for a held question, cut with `~`, and the place, such as `1 of 24`.
   */
  private drawHeading(screen: QuestionScreen, width: number): string {
    const place = `${this.index + 1} of ${this.screens.length}`;
    const room = Math.max(0, width - place.length - 2);
    const isHeld = screen.wait.number === null;
    const asker = screen.kind === "question" ? `${screen.question.key} ${screen.question.card_title}` : screen.question.session;
    const card = truncateToWidth(isHeld ? `${asker} · held` : asker, room, "~");
    const gap = " ".repeat(Math.max(1, width - visibleWidth(card) - place.length));
    return truncateToWidth(card + gap + place, width);
  }

  /** Draws the whole title in bold. */
  private drawTitle(question: Question | SessionQuestion, width: number): string[] {
    return wrapTextWithAnsi(question.title, width).map((row) => this.theme.bold(row));
  }

  /** Wraps the question's paragraphs and its Recommended line, which scroll. */
  private wrapText(question: Question | SessionQuestion, width: number): string[] {
    const why = [question.recommended, question.recommended_why].filter(Boolean).join(", ");
    const paragraphs = why === "" ? question.text : [...question.text, `Recommended: ${why}`];
    return paragraphs.flatMap((paragraph) => wrapTextWithAnsi(paragraph, width));
  }

  /** Returns the last row, which says what to press now; `scrolls` adds the scroll keys. */
  private describeKeys(question: Question | SessionQuestion, scrolls: boolean): string {
    if (this.mode === "saving") return "Saving...";
    if (this.status !== "") return this.status;
    if (this.search.typing) return "Enter keep  Esc clear";
    if (this.mode === "typing") return "Enter next  Esc back";
    if (this.mode === "confirm" && this.pick !== null) {
      const answer = this.pick.kind === "choice" ? `${this.pick.choice.label}: ${this.pick.choice.text}` : this.pick.text;
      return `Save ${answer}? Enter saves, Esc goes back`;
    }
    const labels = question.choices.map((choice) => choice.label.toLowerCase()).join(" ");
    const rec = question.recommended === null ? "" : "  Enter rec";
    // Four choices with every key fit 40 columns, as `a b c d  Enter rec  hl  t type  / ?  Esc`; the scroll keys `jk` may wrap it.
    const scroll = scrolls ? "jk " : "";
    return `${labels}${rec}  ${scroll}hl  t type  / ?  Esc`;
  }

  /** Picks a choice, starts typing, runs `g` or `x`, moves, or closes. */
  private handleChoiceKey(data: string): void {
    const key = readPrintableKey(data);
    if (key === "/") {
      this.setStatus("", "quiet");
      this.search.typing = true;
      return;
    }
    if (matchesKey(data, Key.escape) && this.search.query !== "") return this.clearSearch();
    const screen = this.screens[this.index];
    if (screen === undefined) return;
    this.setStatus("", "quiet");
    const question = screen.kind === "other" ? null : screen.question;
    const isQuestion = question !== null;
    const hasKey = key !== null;
    // A choice label wins over the keys below, so a choice N stays pickable.
    const choice = isQuestion && hasKey ? findChoiceByKey(question, key) : null;
    if (choice !== null) return this.choosePick({ kind: "choice", choice });
    if (screen.kind === "other") {
      const handled = this.handleWaitKey(screen, key);
      if (handled) return;
    }
    const isEnter = matchesKey(data, Key.enter);
    if (isEnter && isQuestion) return this.chooseRecommended(question);
    const proposal = findProposalToOpen(screen.wait);
    const opensProposal = proposal !== null;
    if (isEnter && opensProposal) return this.closeToProposal(proposal);
    if (matchesKey(data, Key.escape)) return this.closeOnce(null);
    if (key === "k" || matchesKey(data, Key.up)) this.scroll = Math.max(0, this.scroll - 1);
    else if (key === "j" || matchesKey(data, Key.down)) this.scroll += 1;
    else if (key === "l" || matchesKey(data, Key.right)) this.showWait(this.index + 1);
    else if (key === "h" || matchesKey(data, Key.left)) this.showWait(this.index - 1);
    else if (key === "t" && isQuestion) this.startTyping();
    else if (key === "r") this.actions.readBoardNow();
    else if (key === "?") this.closeWithHelp();
  }

  /**
   * Runs `g`, and shows the `hub unflag` line for `x` on a flag wait.
   * Returns false for any other key, so the shared keys run.
   */
  private handleWaitKey(screen: OtherScreen, key: string | null): boolean {
    if (key === "x" && findFlagSession(screen.wait) !== null) {
      this.mode = "ending";
      return true;
    }
    if (key !== "g") return false;
    void this.runKey(screen, "g");
    return true;
  }

  /** Ends the wait on Enter, or goes back on Esc. */
  private handleEndKey(data: string): void {
    const screen = this.screens[this.index];
    if (matchesKey(data, Key.enter) && screen?.kind === "other") void this.runKey(screen, "x");
    else if (matchesKey(data, Key.escape)) this.mode = "choices";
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
  private closeOnce(notice: string | null): void {
    if (this.closed) return;
    this.closed = true;
    this.done({ kind: "notice", text: notice });
  }

  /** Closes the screen so the command opens /qg on proposal `id`. */
  private closeToProposal(id: string): void {
    if (this.closed) return;
    this.closed = true;
    this.done({ kind: "proposal", id });
  }

  private chooseRecommended(question: Question | SessionQuestion): void {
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

  /** Moves to the wait at `index`, if there is one, with no pick. */
  private showWait(index: number): void {
    if (index < 0 || index >= this.screens.length) return;
    this.index = index;
    this.scroll = 0;
    this.pick = null;
    this.mode = "choices";
  }

  /**
   * Saves the pick once, with `hub answer --wait` for a session question.
   * A saved question leaves the screen; a kept one stays with the reason
   * on the last row.
   */
  private async savePick(): Promise<void> {
    const screen = this.screens[this.index];
    const pick = this.pick;
    if (screen === undefined || screen.kind === "other" || pick === null) return;
    this.mode = "saving";
    this.tui.requestRender();
    try {
      const outcome = screen.kind === "question"
        ? await this.actions.saveAndTellHub(screen.question, pick)
        : await this.actions.saveSessionAndTellHub(screen.question, pick);
      this.showOutcome(screen, outcome);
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
  private showOutcome(screen: QuestionScreen, outcome: SaveOutcome): void {
    if (outcome.kind === "kept") {
      this.setStatus(`not saved: ${outcome.reason}; press r`, "problem");
      return;
    }
    this.dropScreen(screen);
    this.setStatus(outcome.kind === "saved-with-note" ? outcome.note : "", "held");
  }

  /**
   * Runs the hub command of `g` or `x` once. A wait it ended leaves the
   * screen; the command's first line or its error shows on the last row.
   */
  private async runKey(screen: OtherScreen, key: string): Promise<void> {
    this.mode = "saving";
    this.tui.requestRender();
    try {
      const result = await this.actions.runWaitKey(screen.wait, key);
      const ended = result.ok && result.reread;
      if (ended) this.dropScreen(screen);
      this.setStatus(result.line, result.ok ? "quiet" : "problem");
    } catch (error) {
      this.setStatus(`${key} failed: ${String(error)}; press r`, "problem");
    } finally {
      // A screen left in "saving" ignores every key, Esc included.
      this.mode = "choices";
      this.refresh();
    }
  }

  /** Takes `screen` off the list and keeps the place on the next wait. */
  private dropScreen(screen: WaitScreen): void {
    this.screens = this.screens.filter((other) => other !== screen);
    this.index = Math.min(this.index, Math.max(0, this.screens.length - 1));
    this.scroll = 0;
  }
}

/** Returns the words that name a wait in a status line, a question's title or the wait's text. */
function describeScreen(screen: WaitScreen): string {
  return screen.kind === "other" ? screen.wait.text : screen.question.title;
}

/** Keeps the first `rows - 1` rows and the last row, the keys, so a short screen keeps its keys. */
function fitRows(lines: string[], rows: number): string[] {
  if (lines.length <= rows) return lines;
  return [...lines.slice(0, Math.max(0, rows - 1)), ...lines.slice(-1)];
}

/** Returns the text a search looks in for one wait. */
function screenFields(screen: WaitScreen): string[] {
  if (screen.kind === "question") return searchFields(screen.question);
  if (screen.kind === "other") return [screen.wait.text, screen.wait.card ?? "", screen.wait.session ?? ""];
  return [screen.question.session, screen.question.title, ...screen.question.text];
}

/** Returns the printable character a key sends, such as `a`, or null. */
export function readPrintableKey(data: string): string | null {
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
