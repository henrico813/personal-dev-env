/**
 * The /qg screen. It shows one waiting proposal at a time and runs the
 * user's accept, edit or decline after a confirm line. `e` closes the
 * screen with the proposal to edit, since the editor needs the whole
 * terminal, and the caller opens the screen again after it. Start with
 * `openProposalScreen`.
 */
import type { ExtensionCommandContext } from "@earendil-works/pi-coding-agent";
import { type Component, type Focusable, Input, Key, matchesKey, type TUI, wrapTextWithAnsi } from "@earendil-works/pi-tui";
import { readPrintableKey } from "./answer-screen.ts";
import { layOutAnswer } from "./answer-layout.ts";
import type { ActResult, Exec } from "./board.ts";
import { type ColorKind, paint } from "./colors.ts";
import { answerMoveToTodo, askMoveToTodo, CHANGED_LINE, decideProposal, drawProposal } from "./proposals.ts";
import { type ProposalCard, type ProposalChoice, type ProposalView, readProposals } from "./proposals.ts";

/** What /qg asks of the rest of the extension. */
export interface ProposalActions {
  exec: Exec;
  /** Asks for a board read now, so the strip and the wait list drop a decided proposal. */
  readBoardNow(): void;
  /** Prints a command's help into the chat, such as `qg` for `/qg --help`. */
  showHelp(command: string): void;
}

/** Where /qg opens, such as on the proposal a `/q` wait named, and the result to show first, such as a saved edit's. */
export interface ProposalStart {
  id: string | null;
  last: ActResult | null;
}

/** How /qg closed, to the chat with a notice or to the editor on one proposal. */
export type ProposalClosing = { kind: "closed"; notice: string | null } | { kind: "edit"; proposal: ProposalCard };

/** What /qg says when no proposal waits. */
const NO_PROPOSALS = "No proposal waits";

/**
 * Reads the waiting proposals and opens the screen on `start.id`, or on
 * the first when that one is gone. Shows a notice instead when the read
 * fails or none waits. Resolves when the screen closes.
 */
export async function openProposalScreen(ctx: ExtensionCommandContext, actions: ProposalActions, start: ProposalStart): Promise<ProposalClosing> {
  const proposals = await readProposals(actions.exec);
  if (typeof proposals === "string") {
    ctx.ui.notify(proposals, "error");
    return { kind: "closed", notice: null };
  }
  if (proposals.length === 0) {
    // An edit's line still shows when the proposal left meanwhile.
    ctx.ui.notify(start.last?.line ?? NO_PROPOSALS, "info");
    return { kind: "closed", notice: null };
  }
  const closing = await ctx.ui.custom<ProposalClosing>((tui, _theme, _keybindings, done) => new ProposalScreen(proposals, start, actions, tui, done), {
    overlay: true,
    overlayOptions: { anchor: "top-left", width: "100%", maxHeight: "100%", margin: 0 },
  });
  const notice = closing.kind === "closed" ? closing.notice : null;
  if (notice !== null) ctx.ui.notify(notice, "info");
  return closing;
}

/**
 * Where the screen is in one proposal. `todo` asks whether an accepted
 * rewrite moves to todo, `reason` types a decline's reason, `confirm`
 * waits for Enter, and `saving` waits for a hub command.
 */
type Mode = "keys" | "todo" | "reason" | "confirm" | "saving";

/** A choice and the proposal it was made on, which Enter on the confirm line decides. */
interface Decision {
  proposal: ProposalCard;
  choice: ProposalChoice;
}

/** The component `ctx.ui.custom()` shows for /qg. */
class ProposalScreen implements Component, Focusable {
  private proposals: ProposalCard[];
  private readonly actions: ProposalActions;
  private readonly tui: TUI;
  private readonly done: (closing: ProposalClosing) => void;
  private readonly input = new Input();
  private index = 0;
  private scroll = 0;
  private view: ProposalView = "proposal";
  private mode: Mode = "keys";
  private decision: Decision | null = null;
  /** One line for the last row in place of the keys, such as a refusal. */
  private status = "";
  private statusKind: ColorKind = "quiet";
  private hasFocus = false;
  private closed = false;

  constructor(proposals: ProposalCard[], start: ProposalStart, actions: ProposalActions, tui: TUI, done: (closing: ProposalClosing) => void) {
    this.proposals = proposals;
    this.index = Math.max(0, proposals.findIndex((proposal) => proposal.id === start.id));
    this.actions = actions;
    this.tui = tui;
    this.done = done;
    if (start.last !== null) this.showResult(start.last);
    this.input.onSubmit = (value) => {
      // `hub proposal decline` refuses an empty reason, so Enter waits for text.
      if (value.trim() !== "") this.chooseDecision({ kind: "decline", reason: value.trim() });
    };
    this.input.onEscape = () => {
      this.mode = "keys";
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
    const proposal = this.proposals[this.index];
    if (proposal === undefined) return [];
    const place = { index: this.index, total: this.proposals.length };
    const { top, text } = drawProposal(proposal, place, width, this.view);
    // Read on each draw, since the phone's keyboard changes the row count while the screen is open.
    const screenRows = this.tui.terminal.rows;
    const scrolls = text.length > screenRows - top.length - this.drawBottom(proposal, width, false).length;
    const bottom = this.drawBottom(proposal, width, scrolls);
    const layout = layOutAnswer({ top, text, bottom }, this.scroll, screenRows);
    this.scroll = layout.scroll;
    return layout.rows;
  }

  /**
   * Handles one key. In `keys` mode `a` accepts, `e` edits, `x`
   * declines, `d` shows the present draft, n p h l move, j k scroll,
   * `r` reads again, `?` prints the help and Esc closes.
   */
  handleInput(data: string): void {
    if (this.mode === "reason") this.input.handleInput(data);
    else if (this.mode === "confirm") this.handleConfirmKey(data);
    else if (this.mode === "todo") this.handleTodoKey(data);
    else if (this.mode === "keys") this.handleKey(data);
    this.tui.requestRender();
  }

  invalidate(): void {
    this.input.invalidate();
  }

  /** Draws the reason box when asked for, then the keys row. */
  private drawBottom(proposal: ProposalCard, width: number, scrolls: boolean): string[] {
    const rows: string[] = [];
    if (this.mode === "reason") rows.push(...this.input.render(width));
    const isSaving = this.mode === "saving";
    const hasStatus = this.status !== "";
    const kind = hasStatus && !isSaving ? this.statusKind : "quiet";
    rows.push(...wrapTextWithAnsi(paint(kind, this.describeKeys(proposal, scrolls)), width));
    return rows;
  }

  /** Returns the last row, which says what to press now; `scrolls` adds the scroll keys. */
  private describeKeys(proposal: ProposalCard, scrolls: boolean): string {
    if (this.mode === "saving") return "Working...";
    if (this.status !== "") return this.status;
    // `Move DEMO-1234 to todo? y/n` takes 27 columns; a key over 22 characters wraps the question onto a second row.
    const question = this.mode === "todo" ? askMoveToTodo(proposal) : null;
    if (question !== null) return question;
    if (this.mode === "reason") return "type why, Enter next  Esc back";
    const decision = this.decision;
    const isConfirming = this.mode === "confirm";
    const hasDecision = decision !== null;
    if (isConfirming && hasDecision) return `${describeChoice(decision.choice)}? Enter / Esc`;
    // The row fits 40 columns as `a accept  e edit  x decline  d  n p  ?`; the scroll keys may wrap it.
    const scroll = scrolls ? "  jk" : "";
    return `a accept  e edit  x decline  d  n p${scroll}  ?`;
  }

  /** Starts an accept, edit or decline, shows the draft, moves, scrolls, reads again or closes. */
  private handleKey(data: string): void {
    const proposal = this.proposals[this.index];
    if (proposal === undefined) return;
    this.setStatus("", "quiet");
    const key = readPrintableKey(data);
    if (matchesKey(data, Key.escape)) this.closeOnce({ kind: "closed", notice: null });
    else if (key === "a") this.startAccept(proposal);
    else if (key === "e") this.closeOnce({ kind: "edit", proposal });
    else if (key === "x") this.startReason();
    else if (key === "d") this.toggleView();
    else if (isScrollUpKey(key, data)) this.scroll = Math.max(0, this.scroll - 1);
    else if (isScrollDownKey(key, data)) this.scroll += 1;
    else if (isNextKey(key, data)) this.showProposal(this.index + 1);
    else if (isPreviousKey(key, data)) this.showProposal(this.index - 1);
    else if (key === "r") void this.readAgain();
    else if (key === "?") this.closeWithHelp();
  }

  /** Runs the accept at once on `y` or `n`, with no confirm line, or goes back on Esc. */
  private handleTodoKey(data: string): void {
    const answer = answerMoveToTodo(readPrintableKey(data), matchesKey(data, Key.escape));
    if (answer === "back") this.mode = "keys";
    else if (answer !== null) {
      this.chooseDecision(answer);
      void this.runDecision();
    }
  }

  /** Runs the decision on Enter, or drops it on Esc. */
  private handleConfirmKey(data: string): void {
    if (matchesKey(data, Key.enter)) void this.runDecision();
    else if (matchesKey(data, Key.escape)) {
      this.decision = null;
      this.mode = "keys";
    }
  }

  /** Asks whether a rewrite moves to todo. A new card stays a draft, so it goes straight to the confirm line. */
  private startAccept(proposal: ProposalCard): void {
    if (askMoveToTodo(proposal) === null) this.chooseDecision({ kind: "accept", toTodo: false });
    else this.mode = "todo";
  }

  private startReason(): void {
    this.input.setValue("");
    this.mode = "reason";
  }

  /** Keeps `choice` with the proposal on screen now, so a read that lands before Enter cannot change which one is decided. */
  private chooseDecision(choice: ProposalChoice): void {
    const proposal = this.proposals[this.index];
    if (proposal === undefined) return;
    this.decision = { proposal, choice };
    this.mode = "confirm";
    this.setStatus("", "quiet");
  }

  private toggleView(): void {
    this.view = this.view === "proposal" ? "draft" : "proposal";
    this.scroll = 0;
  }

  /** Moves to the proposal at `index`, if there is one, showing the suggested text, with no choice pending. */
  private showProposal(index: number): void {
    const isInList = index >= 0 && index < this.proposals.length;
    if (!isInList) return;
    this.index = index;
    this.scroll = 0;
    this.view = "proposal";
    this.decision = null;
    this.mode = "keys";
  }

  /**
   * Runs the chosen decision once, on the proposal it was chosen for.
   * The result's line shows on the last row, and the list is read again
   * when the result asks, so a decided proposal leaves the screen.
   */
  private async runDecision(): Promise<void> {
    const decision = this.decision;
    if (decision === null) return;
    const { proposal, choice } = decision;
    this.mode = "saving";
    this.tui.requestRender();
    let result: ActResult;
    try {
      result = await decideProposal(proposal, choice, this.actions.exec);
    } catch (error) {
      result = { ok: false, line: `${choice.kind} failed: ${String(error)}; press r`, reread: false };
    }
    // A screen left in "saving" ignores every key, Esc included.
    this.decision = null;
    this.mode = "keys";
    this.showResult(result);
    if (result.reread) await this.readAgain();
    this.tui.requestRender();
  }

  /**
   * Reads the list again and keeps the place on the same proposal, or on
   * the one after a proposal that left. A choice not yet run on a
   * proposal that left is dropped with `CHANGED_LINE`. Closes with the
   * last row's line when none waits. A failed read keeps the list and
   * shows why.
   */
  private async readAgain(): Promise<void> {
    this.actions.readBoardNow();
    const proposals = await readProposals(this.actions.exec);
    if (typeof proposals === "string") {
      this.setStatus(proposals, "problem");
      return;
    }
    // Taken after the await, since `n` and `p` work while the read runs.
    const current = this.proposals[this.index];
    this.proposals = proposals;
    const kept = proposals.findIndex((proposal) => proposal.id === current?.id);
    const hasLeft = kept < 0;
    this.index = hasLeft ? Math.min(this.index, Math.max(0, proposals.length - 1)) : kept;
    if (hasLeft) this.view = "proposal";
    const isMidDecision = this.mode === "todo" || this.mode === "reason" || this.mode === "confirm";
    if (hasLeft && isMidDecision) {
      // The screen now shows another proposal, so a choice made on the one that left is dropped.
      this.decision = null;
      this.mode = "keys";
      this.setStatus(CHANGED_LINE, "problem");
    }
    this.scroll = 0;
    // The last row's line, such as an accept's, goes out as the closing notice.
    if (proposals.length === 0) this.closeOnce({ kind: "closed", notice: this.status === "" ? NO_PROPOSALS : this.status });
    this.tui.requestRender();
  }

  /** Shows a hub command's line on the last row, in red when it failed. */
  private showResult(result: ActResult): void {
    this.setStatus(result.line, result.ok ? "quiet" : "problem");
  }

  private setStatus(text: string, kind: ColorKind): void {
    this.status = text;
    this.statusKind = kind;
  }

  /** Closes the screen and prints its help, which the screen would hide. */
  private closeWithHelp(): void {
    this.closeOnce({ kind: "closed", notice: null });
    this.actions.showHelp("qg");
  }

  /** Closes the screen once, even when a read and a key both ask. */
  private closeOnce(closing: ProposalClosing): void {
    if (this.closed) return;
    this.closed = true;
    this.done(closing);
  }
}

/** Returns true for `k` or Up, which scroll the text up. */
function isScrollUpKey(key: string | null, data: string): boolean {
  return key === "k" || matchesKey(data, Key.up);
}

/** Returns true for `j` or Down, which scroll the text down. */
function isScrollDownKey(key: string | null, data: string): boolean {
  return key === "j" || matchesKey(data, Key.down);
}

/** Returns true for `n`, `l` or Right, which show the next proposal. */
function isNextKey(key: string | null, data: string): boolean {
  return key === "n" || key === "l" || matchesKey(data, Key.right);
}

/** Returns true for `p`, `h` or Left, which show the previous proposal. */
function isPreviousKey(key: string | null, data: string): boolean {
  return key === "p" || key === "h" || matchesKey(data, Key.left);
}

/** Returns the confirm line's question, such as `Accept, keep draft` or `Decline: duplicate`. An accept reaches it only for a new card. */
function describeChoice(choice: ProposalChoice): string {
  if (choice.kind === "accept") return "Accept, keep draft";
  if (choice.kind === "decline") return `Decline: ${choice.reason}`;
  return "Save the edit";
}
