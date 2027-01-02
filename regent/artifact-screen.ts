/**
 * The `/artifacts` screens. They cover the bottom half of the terminal,
 * so Pi's chat stays in view above them and the footer's last row below
 * them, and they take every color from Pi's theme. The reader draws diffs
 * in diff colors, code verbatim, and markdown as Pi renders agent output.
 * The screen holds the current `Screen`; each key goes to `pressScreenKey`
 * in artifacts.ts, and the effect it returns runs here. Start with
 * `openArtifactScreen`.
 */
import { type ExtensionCommandContext, getMarkdownTheme, type KeybindingsManager, type Theme, type ThemeColor } from "@earendil-works/pi-coding-agent";
import {
  type Component,
  decodeKittyPrintable,
  Key,
  Markdown,
  matchesKey,
  stripTerminalSequences,
  type TUI,
  type TuiMouseEvent,
  type TuiMouseEventResult,
  truncateToWidth,
  visibleWidth,
} from "@earendil-works/pi-tui";
import { spawn } from "node:child_process";
import type { ArtifactRead } from "./artifact-source.ts";
import {
  type Artifact,
  type ArtifactList,
  type ArtifactOwner,
  applyDecisionResult,
  applySendResult,
  type CommentBox,
  type CommentTarget,
  type Decision,
  type DecisionOutcome,
  type DecisionTarget,
  type DocKey,
  type Effect,
  fenceFrontMatter,
  findRowIndex,
  keepInView,
  listDocPages,
  type ListReadMode,
  type ListRow,
  type ListState,
  makeListState,
  mapRowsToSourceLines,
  type Notice,
  type OpenArtifact,
  openReader,
  pickRenderMode,
  pressScreenKey,
  refreshListState,
  type RenderMode,
  type Screen,
  type SendResult,
  showReaderPage,
  type Viewport,
  type WrappedRow,
  wrapSourceLines,
} from "./artifacts.ts";

/** What the screen calls to list, load and send. Each gives the result the screen shows. */
export interface ScreenDeps {
  readList(mode: ListReadMode): Promise<ArtifactList>;
  load(artifact: Artifact): Promise<ArtifactRead>;
  send(target: CommentTarget): Promise<SendResult>;
  /** Sends a decision on `artifact`, and saves it after a `sent` result. */
  decide(target: DecisionTarget, artifact: Artifact): Promise<DecisionOutcome>;
  /** Returns the decision the user made on an artifact since the screen opened or reloaded, or undefined. */
  findMark(artifact: Artifact): Decision | undefined;
  /** Reports whether feedback for `session` delivers to this hub's Pi chat. */
  isOwnHub(session: string | null): boolean;
}

/** Columns before an artifact's label in the list, as in `> ✓ research `. */
const LABEL_COLUMN = 13;

/** Visible characters kept for the kind column so wide kinds stay aligned. */
const KIND_WIDTH = LABEL_COLUMN - 5;

/** Rows of Pi's footer left in view under the screen. */
const FOOTER_ROWS_SHOWN = 1;

/** The fewest rows the screen takes, so a short terminal still shows a body row and the keys. */
const MIN_ROWS = 6;

/** Rows the reader's title and its two key rows take. */
const READER_FRAME_ROWS = 3;

/** The words each failed step puts before its message. */
const STEP_NAMES: Record<string, string> = {
  artifacts: "hub artifacts",
  list: "the artifact list",
};

/** A screen's rows, the body from the top and the footer that stays on the bottom rows. */
interface Drawn {
  body: string[];
  footer: string[];
}

/**
 * Shows the screen at once with an empty list and reads the list while
 * the user waits, drawing rows as they arrive. Runs keys until the user
 * closes it.
 */
export async function openArtifactScreen(ctx: ExtensionCommandContext, deps: ScreenDeps): Promise<void> {
  const start: Screen = { kind: "list", list: makeListState([]) };
  await ctx.ui.custom<void>((tui, theme, keybindings, done) => new ArtifactScreen(tui, theme, keybindings, start, deps, done).startList(), {
    overlay: true,
    overlayOptions: { anchor: "bottom-center", width: "100%", margin: { bottom: FOOTER_ROWS_SHOWN } },
  });
}

/** The overlay. It keeps where the list and the reader are scrolled to, which the pure state leaves to the screen. */
class ArtifactScreen implements Component {
  private listTop = 0;
  private readerTop = 0;
  /** A step that runs, such as `Reading the artifacts...`, or null. Keys wait until it ends. */
  private busy: string | null = null;
  /** False while a send runs, so Escape waits and the user sees the send's result. */
  private busyCanClose = true;
  /** True after a page key, so the next draw puts the cursor row, or the list's selected row, at the top. */
  private paged = false;
  /** Rows the wheel moved the reader's cursor since the last draw. The text scrolls as many, so the cursor keeps its screen row. */
  private wheelRows = 0;
  /** A running list read's message, such as `Reading artifacts...`, or null. Keys keep working meanwhile. */
  private loading: string | null = null;
  /** Counts list reads, so rows from a read that `r` replaced are dropped. */
  private listRead = 0;
  /** True once the overlay closed. A list read that ends later shows nothing. */
  private closed = false;
  /** The last rendered artifact, kept until its lines, width or render mode change, since rendering markdown is slow. */
  private layout: { lines: string[]; columns: number; mode: RenderMode; rows: WrappedRow[] } | null = null;

  constructor(
    private readonly tui: TUI,
    private readonly theme: Theme,
    private readonly keybindings: KeybindingsManager,
    private screen: Screen,
    private readonly deps: ScreenDeps,
    private readonly done: () => void,
  ) {}

  /** Starts a list read whose rows replace the list when it finishes, and returns this screen. */
  startList(mode: ListReadMode = "open"): this {
    this.listRead += 1;
    const read = this.listRead;
    this.loading = "Reading artifacts...";
    void this.deps
      .readList(mode)
      .then((list) => {
        const isCurrent = read === this.listRead && !this.closed;
        if (isCurrent) this.showListResult(list);
      })
      .finally(() => {
        if (read !== this.listRead) return;
        this.loading = null;
        this.tui.requestRender();
      });
    this.tui.requestRender();
    return this;
  }

  /** Puts a list read's rows on the screen, keeping the selected row, or shows its failure. */
  private showListResult(list: ArtifactList): void {
    const screen = this.screen;
    if (!list.ok) {
      // An open reader stays open; Escape then shows the failure.
      if (screen.kind !== "reader") this.screen = { kind: "failure", step: list.step, message: list.message };
    } else if (screen.kind === "failure") {
      this.screen = { kind: "list", list: makeListState(list.sessions) };
    } else {
      this.screen = { ...screen, list: refreshListState(screen.list, list.sessions) };
    }
    this.tui.requestRender();
  }

  /** Closes the overlay. */
  private close(): void {
    this.closed = true;
    this.done();
  }

  invalidate(): void {
    this.layout = null;
  }

  /** Returns the screen's height, half the terminal, so the chat above and the footer's last row below stay in view. */
  private measureHeight(): number {
    const rows = this.tui.terminal.rows;
    const half = Math.max(MIN_ROWS, Math.ceil(rows / 2));
    return Math.max(1, Math.min(rows - FOOTER_ROWS_SHOWN, half));
  }

  /**
   * Returns exactly the screen's height of lines, each padded to `width`
   * so no chat text shows beside a short row. The footer takes the
   * bottom rows and the body is cut to fit above it.
   */
  render(width: number): string[] {
    const height = this.measureHeight();
    const { body, footer } = this.drawLines(width, height);
    const shownFooter = footer.slice(-height);
    const room = height - shownFooter.length;
    const top = body.slice(0, room);
    const gap = Array<string>(room - top.length).fill("");
    return [...top, ...gap, ...shownFooter].map((line) => padToWidth(truncateToWidth(line, width, "~"), width));
  }

  handleInput(data: string): void {
    // Two Escapes pressed quickly can arrive as one chunk, which no key matches.
    const isEscapeRun = data.length > 1 && /^\x1b+$/.test(data);
    if (isEscapeRun) {
      for (const escape of data) this.handleInput(escape);
      return;
    }
    const key: DocKey | null = this.keybindings.matches(data, "app.editor.external") ? { name: "editor" } : readKey(data);
    if (key !== null) this.pressKey(key);
  }

  /**
   * Turns a mouse wheel turn or a swipe over the screen into a `wheel`
   * key. It claims every wheel event over the screen, so Pi never
   * scrolls the chat behind it. Other mouse events go back to Pi, so its
   * text selection still works.
   */
  handleMouse(event: TuiMouseEvent): TuiMouseEventResult | undefined {
    if (event.type !== "wheel") return undefined;
    const rows = event.wheelDelta ?? 0;
    if (rows !== 0) this.pressKey({ name: "wheel", rows });
    return { handled: true };
  }

  /** Applies one key from the keyboard or the wheel, unless a step runs. */
  private pressKey(key: DocKey): void {
    if (this.busy !== null) {
      // Escape still closes during a slow read, but never while a send runs, so its result is seen.
      if (key.name === "escape" && this.busyCanClose) this.close();
      return;
    }
    const columns = Math.max(1, this.tui.terminal.columns - 1);
    const mode = this.screen.kind === "reader" ? this.findReaderMode(this.screen.doc) : "markdown";
    const viewport: Viewport = { rows: this.measureReaderRows(), layOut: (lines) => this.layOutReader(lines, columns, mode) };
    const isReading = this.screen.kind === "reader" && this.screen.doc.comment === null;
    const isListing = this.screen.kind === "list";
    const isScrolling = isReading || isListing;
    const isWheel = key.name === "wheel";
    this.paged = isScrolling && isPageKey(key);
    if (isReading && isWheel) this.wheelRows += key.rows;
    const { screen, effect } = pressScreenKey(this.screen, key, viewport);
    this.screen = screen;
    void this.runEffect(effect);
    this.tui.requestRender();
  }

  /** Returns the active page's render mode for `doc`. */
  private findReaderMode(doc: OpenArtifact): RenderMode {
    const pages = listDocPages(doc.artifact);
    const shown = pages[doc.page] ?? doc.artifact;
    return pickRenderMode(shown.kind, doc.fileName);
  }

  /** Returns the reader's body rows, the screen's height without its title and key rows. */
  private measureReaderRows(): number {
    return Math.max(1, this.measureHeight() - READER_FRAME_ROWS);
  }

  /** Renders an artifact's lines at `columns`, or returns the rows rendered last time for the same lines, width and mode. */
  private layOutReader(lines: string[], columns: number, mode: RenderMode): WrappedRow[] {
    const cached = this.layout;
    const isCached = cached !== null && cached.lines === lines && cached.columns === columns && cached.mode === mode;
    if (isCached) return cached.rows;
    const rows =
      mode === "diff"
        ? renderDiffRows(lines, columns, this.theme)
        : mode === "plain"
          ? renderPlainRows(lines, columns, this.theme)
          : renderMarkdownRows(lines, columns);
    this.layout = { lines, columns, mode, rows };
    return rows;
  }

  /** Runs what a key asked for, and shows its result. */
  private async runEffect(effect: Effect): Promise<void> {
    if (effect.kind === "close") return this.close();
    if (effect.kind === "none") return;
    if (effect.kind === "reload") {
      this.listTop = 0;
      this.screen = { kind: "list", list: makeListState([]) };
      this.startList("reload");
      return;
    }
    if (effect.kind === "load") return this.openArtifact(effect.name, effect.session, effect.owner, effect.artifact);
    if (effect.kind === "turn") return this.turnPage(effect.page, effect.artifact);
    if (effect.kind === "edit") return this.editArtifact(effect.artifact);
    if (effect.kind === "decide") {
      const words = effect.target.decision === "approved" ? "Sending the approval..." : "Sending the rejection...";
      let shouldRefresh = false;
      await this.runWhileBusy(words, false, async () => {
        const outcome = await this.deps.decide(effect.target, effect.artifact);
        const next = applyDecisionResult(this.screen, outcome);
        this.screen = next.screen;
        shouldRefresh = next.refresh;
      });
      const canRefresh = shouldRefresh && !this.closed;
      if (canRefresh) this.startList("refresh");
      return;
    }
    await this.runWhileBusy("Sending the comment...", false, async () => {
      const result = await this.deps.send(effect.target);
      if (this.screen.kind === "reader") this.screen = { ...this.screen, doc: applySendResult(this.screen.doc, result) };
    });
  }

  /** Reads an artifact and opens the reader on it, or names the failed read under the list. */
  private async openArtifact(name: string, session: string | null, owner: ArtifactOwner, artifact: Artifact): Promise<void> {
    await this.runWhileBusy("Opening the artifact...", true, async () => {
      if (this.screen.kind !== "list" || artifact.source.kind !== "file") return;
      const read = await this.deps.load(artifact);
      // Rows may have arrived while the file was read.
      const list = this.screen.kind === "list" ? this.screen.list : makeListState([]);
      if (read.ok) {
        this.readerTop = 0;
        this.wheelRows = 0;
        this.screen = openReader(list, name, session, owner, artifact, artifact.source.path, read.lines);
      } else {
        this.screen = { kind: "list", list: { ...list, readError: { name, session, owner, artifact, message: read.message } } };
      }
    });
  }

  /** Reads another page of the open doc and shows it from the top, or names the failed read under the page shown. */
  private async turnPage(page: number, artifact: Artifact): Promise<void> {
    await this.runWhileBusy("Opening the page...", true, async () => {
      if (artifact.source.kind !== "file") return;
      const read = await this.deps.load(artifact);
      if (this.screen.kind !== "reader") return;
      const doc = this.screen.doc;
      if (!read.ok) {
        this.screen = { ...this.screen, doc: { ...doc, notice: { text: read.message, tone: "problem" } } };
        return;
      }
      this.readerTop = 0;
      this.wheelRows = 0;
      this.screen = { ...this.screen, doc: showReaderPage(doc, page, artifact.source.path, read.lines) };
    });
  }

  /**
   * Opens the artifact's file in the editor Pi's ctrl+g opens, with Pi's
   * screen stopped until the editor exits. An open reader then shows the
   * file as the editor left it.
   */
  private async editArtifact(artifact: Artifact): Promise<void> {
    if (artifact.source.kind !== "file") return;
    const path = artifact.source.path;
    this.tui.stop();
    let failure: string | null;
    try {
      failure = await runEditor(findEditorCommand(), path);
    } finally {
      this.tui.start();
      this.tui.requestRender(true);
    }
    if (failure !== null) return this.showNotice({ text: failure, tone: "problem" });
    if (this.screen.kind !== "reader") return;
    await this.runWhileBusy("Reading the artifact again...", true, async () => {
      const read = await this.deps.load(artifact);
      if (this.screen.kind !== "reader") return;
      const doc = this.screen.doc;
      const next = read.ok ? { ...doc, lines: read.lines } : { ...doc, notice: { text: read.message, tone: "problem" as const } };
      this.screen = { ...this.screen, doc: next };
    });
  }

  /** Shows a notice under the list or the reader, whichever is open. */
  private showNotice(notice: Notice): void {
    const screen = this.screen;
    if (screen.kind === "list") this.screen = { ...screen, list: { ...screen.list, notice } };
    if (screen.kind === "reader") this.screen = { ...screen, doc: { ...screen.doc, notice } };
    this.tui.requestRender();
  }

  /** Runs `step` with `words` shown, then draws again. `canClose` lets Escape close the screen meanwhile. */
  private async runWhileBusy(words: string, canClose: boolean, step: () => Promise<void>): Promise<void> {
    this.busy = words;
    this.busyCanClose = canClose;
    this.tui.requestRender();
    try {
      await step();
    } finally {
      this.busy = null;
      this.tui.requestRender();
    }
  }

  /** Returns the rows of the current screen, before they are cut to the width. */
  private drawLines(width: number, height: number): Drawn {
    const screen = this.screen;
    if (screen.kind === "failure") return this.drawFailure(screen.step, screen.message, width);
    if (screen.kind === "list") return this.drawList(screen.list, width, height);
    if (screen.doc.comment !== null) return this.drawComment(screen.doc, screen.doc.comment, width, height);
    return this.drawReader(screen.doc, width, height);
  }

  /** Paints text in one of Pi's theme colors. */
  private color(color: ThemeColor, text: string): string {
    return this.theme.fg(color, text);
  }

  /** A title row, as in `─ Artifacts ──── 1/3 · 2 sessions ─`, with `left` already colored. */
  private drawTitle(left: string, right: string, width: number): string {
    const tail = right === "" ? "" : ` ${right} ─`;
    const room = Math.max(1, width - 3 - visibleWidth(tail) - 1);
    const title = truncateToWidth(left, room, "~");
    const fill = Math.max(1, width - 3 - visibleWidth(title) - visibleWidth(tail));
    const end = right === "" ? "" : ` ${this.color("muted", right)} ${this.color("border", "─")}`;
    return `${this.color("border", "─ ")}${title}${this.color("border", ` ${"─".repeat(fill)}`)}${end}`;
  }

  /** Returns the bold accent title text, as Pi draws a heading. */
  private drawHeading(text: string): string {
    return this.theme.bold(this.color("accent", text));
  }

  /** Key hints as Pi draws them, each key dim and its words muted, as in `y approve  n reject`. */
  private drawKeys(pairs: [string, string][]): string {
    return pairs.map(([key, words]) => this.color("dim", key) + this.color("muted", ` ${words}`)).join("  ");
  }

  /** The keys row, or the running step in its place. */
  private drawKeyRows(rows: [string, string][][]): string[] {
    if (this.busy !== null) return [this.color("muted", this.busy)];
    return rows.map((pairs) => this.drawKeys(pairs));
  }

  /** A notice wrapped to the width, green for a send that arrived and red for a failure. */
  private drawNotice(notice: Notice, width: number): string[] {
    const color: ThemeColor = notice.tone === "done" ? "success" : "error";
    return wrapPlain(notice.text, width).map((line) => this.color(color, line));
  }

  /** The mark of a decision, a green check or a red cross, or "" before a decision. */
  private drawMark(decision: Decision | undefined): string {
    if (decision === "approved") return this.color("success", "✓");
    if (decision === "rejected") return this.color("error", "✗");
    return "";
  }

  /** The screen that names a failed list read. */
  private drawFailure(step: string, message: string, width: number): Drawn {
    const why = `${STEP_NAMES[step] ?? step}: ${message}`;
    return {
      body: [
        this.drawTitle(this.drawHeading("Artifacts"), "", width),
        this.color("error", "Could not read the artifacts"),
        ...wrapPlain(why, width).map((line) => this.color("error", line)),
      ],
      footer: this.drawKeyRows([[["r", "retry"], ["esc", "close"]]]),
    };
  }

  /**
   * The list of each session's artifacts, scrolled so the selected row
   * stays in view. The title shows the selected artifact's place, as in
   * `3/11 · 5 sessions`.
   */
  private drawList(list: ListState, width: number, height: number): Drawn {
    const artifactRows = list.rows.filter((row) => row.kind === "artifact");
    const artifactCount = artifactRows.length;
    const sessionCount = new Set(artifactRows.map((row) => row.name)).size;
    const loading = this.loading === null ? [] : [this.color("muted", this.loading)];
    if (artifactCount === 0) {
      const title = this.drawTitle(this.drawHeading("Artifacts"), "", width);
      const why = wrapPlain("Any text an agent puts here with hub artifacts add shows until you approve or reject it, or its card is done.", width);
      const body = this.loading === null ? [title, this.color("muted", "No artifacts to review"), ...why.map((line) => this.color("muted", line))] : [title];
      return { body, footer: [...loading, ...this.drawKeyRows([[["r", "reload"], ["esc", "close"]]])] };
    }
    const sessions = sessionCount === 1 ? "1 session" : `${sessionCount} sessions`;
    const place = list.rows.slice(0, list.selected + 1).filter((row) => row.kind === "artifact").length;
    const header = this.drawTitle(this.drawHeading("Artifacts"), `${place}/${artifactCount} · ${sessions}`, width);
    const readError = list.readError === null ? [] : wrapPlain(list.readError.message, width).map((line) => this.color("error", line));
    const notice = list.notice === null ? [] : this.drawNotice(list.notice, width);
    const retryKey = list.readError === null ? "reload" : "retry";
    const keys = this.drawKeyRows([
      [["y", "approve"], ["n", "reject"], ["^g", "edit"], ["r", retryKey]],
      [["j/k space/b", "move"], ["enter", "read"], ["esc", "close"]],
    ]);
    const footer = [...readError, ...notice, ...loading, ...keys];
    const bodyRows = Math.max(1, height - 1 - footer.length);
    const body: string[] = [];
    let selectedFirst = 0;
    let selectedLast = 0;
    for (const [at, row] of list.rows.entries()) {
      const isSelected = at === list.selected;
      if (isSelected) selectedFirst = body.length;
      body.push(...this.drawListRow(row, isSelected, width));
      if (isSelected) selectedLast = body.length - 1;
    }
    // Keep the session heading above the first artifact in view at the top.
    const first = list.rows[list.selected - 1]?.kind === "session" ? Math.max(0, selectedFirst - 1) : selectedFirst;
    if (this.paged) this.listTop = Math.min(first, Math.max(0, body.length - bodyRows));
    this.paged = false;
    this.listTop = keepInView(this.listTop, first, selectedLast, bodyRows);
    return { body: [header, ...body.slice(this.listTop, this.listTop + bodyRows)], footer };
  }

  /**
   * One list row, a session heading or an artifact with its decision
   * mark, its kind and its label wrapped under the label. An approved
   * label is green and a rejected one red, and the selected row takes
   * the accent color, as Pi's own lists do.
   */
  private drawListRow(row: ListRow, isSelected: boolean, width: number): string[] {
    if (row.kind === "session") {
      const isNamedHubSession = row.owner === "hub" && row.name !== "hub";
      const tag = row.card ?? (isNamedHubSession ? "hub" : null);
      const card = tag === null ? "" : `  ${this.color("muted", tag)}`;
      return [this.theme.bold(this.color("text", row.name)) + card];
    }
    const { artifact } = row;
    const isMissing = artifact.source.kind === "missing";
    const label = artifact.source.kind === "missing" ? `missing: ${artifact.source.reason}  ${artifact.label}` : artifact.label;
    const decision = this.deps.findMark(artifact);
    const marker = isSelected ? this.color("accent", "> ") : "  ";
    const mark = decision === undefined ? "  " : `${this.drawMark(decision)} `;
    const labelColor = pickLabelColor(isMissing, isSelected, decision);
    const kindColor: ThemeColor = isMissing || isSelected ? labelColor : "muted";
    const kind = this.color(kindColor, `${formatKindCell(artifact.kind)} `);
    const labelRows = wrapPlain(label, Math.max(1, width - LABEL_COLUMN));
    return labelRows.map((text, at) => {
      const prefix = at === 0 ? marker + mark + kind : " ".repeat(LABEL_COLUMN);
      return prefix + this.color(labelColor, text);
    });
  }

  /**
   * The reader, with a title and the line position, the rendered text
   * with the cursor row marked, and the keys. A doc with part pages
   * shows its page before the line, as in `p 2/9 · L 1/40`, which names
   * the `p` key without a key row of its own.
   */
  private drawReader(doc: OpenArtifact, width: number, height: number): Drawn {
    const rows = this.layOutReader(doc.lines, width - 1, this.findReaderMode(doc));
    const pages = listDocPages(doc.artifact);
    const shown = pages[doc.page] ?? doc.artifact;
    // The mark is the doc's, since `y` and `n` decide the whole doc on every page.
    const decision = this.deps.findMark(doc.artifact);
    const mark = decision === undefined ? "" : `${this.drawMark(decision)} `;
    const page = pages.length > 1 ? `p ${doc.page + 1}/${pages.length} · ` : "";
    const heading = `${shown.kind}  ${shown.label}`;
    const title = this.drawTitle(mark + this.drawHeading(heading), `${page}L ${doc.cursor.line}/${doc.lines.length}`, width);
    const notice = doc.notice === null ? [] : this.drawNotice(doc.notice, width);
    const keys = this.drawKeyRows([
      [["y", "approve"], ["n", "reject"], ["^g", "edit"], ["esc", "back"]],
      [["j/k space/b", "move"], ["c/f", "line/file note"]],
    ]);
    const footer = [...notice, ...keys];
    const bodyRows = Math.max(1, height - 1 - footer.length);
    const cursor = findRowIndex(rows, doc.cursor);
    const lastTop = Math.max(0, rows.length - bodyRows);
    if (this.paged) this.readerTop = Math.min(cursor, lastTop);
    this.paged = false;
    this.readerTop = Math.min(Math.max(0, this.readerTop + this.wheelRows), lastTop);
    this.wheelRows = 0;
    this.readerTop = keepInView(this.readerTop, cursor, cursor, bodyRows);
    const body = rows.slice(this.readerTop, this.readerTop + bodyRows).map((row, at) => {
      const isCursor = this.readerTop + at === cursor;
      return (isCursor ? this.color("accent", ">") : " ") + row.text;
    });
    return { body: [title, ...body], footer };
  }

  /** The comment box, with the draft, and after a failed send the hub's line and what the user can do. */
  private drawComment(doc: OpenArtifact, box: CommentBox, width: number, height: number): Drawn {
    const scope = box.scope.kind === "line" ? `L${box.scope.line}` : "whole file";
    const destination = this.deps.isOwnHub(doc.session) ? "hub chat" : doc.name;
    // Wrapped, so a long session name never hides the scope.
    const top = wrapPlain(`To ${destination} · ${doc.artifact.kind} · ${scope}`, width).map((line) => this.drawHeading(line));
    const failure = box.sendFailure;
    let help: string[];
    if (box.sending) help = [this.color("muted", this.busy ?? "Sending the comment...")];
    else if (failure?.outcome === "not-sent") {
      top.unshift(this.color("error", "Comment not sent"));
      help = [
        ...wrapPlain(failure.line, width).map((line) => this.color("error", line)),
        this.color("warning", "Your draft is still here."),
        this.color("warning", "It is read-only until you press e."),
        this.drawKeys([["r", "retry"], ["e", "edit"], ["esc", "reader"]]),
      ];
    } else if (failure !== null) {
      top.unshift(this.color("warning", "Comment may not be sent"));
      help = [
        ...wrapPlain(failure.line, width).map((line) => this.color("warning", line)),
        this.color("warning", "Your draft is still here."),
        this.color("warning", "Do not send it again yet."),
        this.drawKeys([["e", "edit"], ["esc", "reader"]]),
      ];
    } else {
      help = [this.drawKeys([["enter", "send"], ["\\+enter", "new line"]]), this.drawKeys([["esc", "cancel"], ["backspace", "edits"]])];
    }
    const cursorMark = box.editable ? "_" : "";
    const draft = (box.text + cursorMark).split("\n").flatMap((line) => wrapPlain(line, width));
    // A long draft shows its end, where the user types.
    const room = Math.max(1, height - top.length - help.length - 1);
    return { body: [...top, ...draft.slice(-room)], footer: ["", ...help] };
  }
}

/** Cuts or pads a kind tag to `KIND_WIDTH` so every label starts at `LABEL_COLUMN`. */
function formatKindCell(kind: string): string {
  const cut = kind.length > KIND_WIDTH ? kind.slice(0, KIND_WIDTH) : kind;
  return cut.padEnd(KIND_WIDTH);
}

/** Returns a label's color, by whether its row is missing, selected, approved or rejected. */
function pickLabelColor(isMissing: boolean, isSelected: boolean, decision: Decision | undefined): ThemeColor {
  if (isMissing) return "warning";
  if (isSelected) return "accent";
  if (decision === "approved") return "success";
  if (decision === "rejected") return "error";
  return "text";
}

/** Renders unified diff lines wrapped verbatim with Pi's diff theme colors per source line. */
function renderDiffRows(lines: string[], columns: number, theme: Theme): WrappedRow[] {
  const wrapped = wrapSourceLines(lines, columns);
  if (wrapped.length === 0) return [{ text: "", sourceLine: 1 }];
  return wrapped.map((row) => {
    const source = lines[row.sourceLine - 1] ?? "";
    const color = pickDiffColor(source);
    return { text: theme.fg(color, row.text), sourceLine: row.sourceLine };
  });
}

/** Picks Pi's theme color for one unified diff line. */
function pickDiffColor(line: string): ThemeColor {
  const isHeader = line.startsWith("+++") || line.startsWith("---") || line.startsWith("diff --git ") || line.startsWith("index ");
  if (isHeader) return "muted";
  if (line.startsWith("@@")) return "accent";
  if (line.startsWith("+")) return "toolDiffAdded";
  if (line.startsWith("-")) return "toolDiffRemoved";
  return "toolDiffContext";
}

/** Renders plain text or source code lines wrapped verbatim in the theme's text color. */
function renderPlainRows(lines: string[], columns: number, theme: Theme): WrappedRow[] {
  const wrapped = wrapSourceLines(lines, columns);
  if (wrapped.length === 0) return [{ text: "", sourceLine: 1 }];
  return wrapped.map((row) => ({ text: theme.fg("text", row.text), sourceLine: row.sourceLine }));
}

/**
 * Renders an artifact's lines as Pi renders agent output, each row with
 * the source line it came from, so a line comment names a line of the
 * file. An empty file gives one blank row.
 */
function renderMarkdownRows(lines: string[], columns: number): WrappedRow[] {
  const markdown = new Markdown(fenceFrontMatter(lines).join("\n"), 0, 0, getMarkdownTheme());
  const rendered = [...markdown.render(Math.max(1, columns))];
  if (rendered.length === 0) return [{ text: "", sourceLine: 1 }];
  const sourceLines = mapRowsToSourceLines(rendered.map(stripTerminalSequences), lines);
  return rendered.map((text, at) => ({ text, sourceLine: sourceLines[at] }));
}

/** Returns the editor command Pi's own ctrl+g falls back to, from `VISUAL` or `EDITOR`. */
function findEditorCommand(): string {
  return process.env.VISUAL || process.env.EDITOR || "nano";
}

/** Runs `command` on `path` in this terminal and waits for it to exit. Returns null, or why it failed. */
function runEditor(command: string, path: string): Promise<string | null> {
  const [program = "nano", ...args] = command.split(" ").filter(Boolean);
  return new Promise((resolve) => {
    const child = spawn(program, [...args, path], { stdio: "inherit" });
    child.on("error", (error) => resolve(`could not start ${program}: ${error.message}`));
    child.on("close", (code, signal) => resolve(code === 0 ? null : `${program} ended with ${code ?? signal}`));
  });
}

/** Pads a line with spaces to `width` columns. */
function padToWidth(line: string, width: number): string {
  return line + " ".repeat(Math.max(0, width - visibleWidth(line)));
}

/** Wraps plain text at spaces to `width`, as the reader does, with each row no wider than `width`. */
function wrapPlain(text: string, width: number): string[] {
  return wrapSourceLines([text], width).map((row) => row.text);
}

/** Reports whether a key pages the list or the reader, as space, `b`, Page Down and Page Up do. */
function isPageKey(key: DocKey): boolean {
  if (key.name === "text") return key.text === " " || key.text === "b";
  return key.name === "pageUp" || key.name === "pageDown";
}

/** Pi's start and end marks around pasted text. */
const PASTE_MARKS = /\x1b\[20[01]~/g;

/** Turns terminal input into a key, or null for input the screens do not use. */
function readKey(data: string): DocKey | null {
  if (matchesKey(data, Key.escape)) return { name: "escape" };
  if (matchesKey(data, Key.enter)) return { name: "enter" };
  if (matchesKey(data, Key.backspace)) return { name: "backspace" };
  if (matchesKey(data, Key.up)) return { name: "up" };
  if (matchesKey(data, Key.down)) return { name: "down" };
  if (matchesKey(data, Key.pageUp)) return { name: "pageUp" };
  if (matchesKey(data, Key.pageDown)) return { name: "pageDown" };
  const kitty = decodeKittyPrintable(data);
  if (kitty !== undefined) return { name: "text", text: kitty };
  const text = data.replace(PASTE_MARKS, "").replace(/\r?\n/g, " ");
  const isPrintable = text !== "" && !/[\x00-\x1f\x7f]/.test(text);
  return isPrintable ? { name: "text", text } : null;
}
