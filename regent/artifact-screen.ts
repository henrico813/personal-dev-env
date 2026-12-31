/**
 * The `/artifacts` screens, drawn in a full-terminal overlay so a phone
 * with its keyboard up still shows the key help. It holds the current
 * `Screen`; each key goes to `pressScreenKey` in artifacts.ts, and the
 * effect it returns runs here. Start with `openArtifactScreen`.
 */
import type { ExtensionCommandContext, Theme } from "@earendil-works/pi-coding-agent";
import { type Component, decodeKittyPrintable, Key, matchesKey, type TUI, truncateToWidth } from "@earendil-works/pi-tui";
import { basename } from "node:path";
import type { ArtifactRead, ListProgress } from "./artifact-source.ts";
import {
  type Artifact,
  applySendResult,
  type CommentBox,
  type CommentTarget,
  type DocKey,
  type Effect,
  findRowIndex,
  keepInView,
  type ListRow,
  type ListState,
  makeListState,
  type OpenArtifact,
  openReader,
  pressScreenKey,
  refreshListState,
  type Screen,
  type SendResult,
  wrapSourceLines,
} from "./artifacts.ts";
import { paint } from "./colors.ts";

/** What the screen calls to list, load and send. Each gives the result the screen shows. */
export interface ScreenDeps {
  /** Lists the artifacts, calling `show` as rows arrive. `fresh` reads every card again. */
  readList(show: (progress: ListProgress) => void, fresh: boolean): Promise<unknown>;
  load(artifact: Artifact): Promise<ArtifactRead>;
  send(target: CommentTarget): Promise<SendResult>;
}

/** Columns before an artifact's label in the list, as in `> research `. */
const LABEL_COLUMN = 11;

/** The words each failed step puts before its message. */
const STEP_NAMES: Record<string, string> = {
  sessions: "the session list",
  run: "the run folder",
  list: "the artifact list",
};

/**
 * Shows the screen at once with an empty list and reads the list while
 * the user waits, drawing rows as they arrive. Runs keys until the user
 * closes it.
 */
export async function openArtifactScreen(ctx: ExtensionCommandContext, deps: ScreenDeps): Promise<void> {
  const start: Screen = { kind: "list", list: makeListState([]) };
  await ctx.ui.custom<void>((tui, theme, _keybindings, done) => new ArtifactScreen(tui, theme, start, deps, done).startList(false), {
    overlay: true,
    overlayOptions: { anchor: "top-left", width: "100%", maxHeight: "100%", margin: 0 },
  });
}

/** The overlay. It keeps where the list and the reader are scrolled to, which the pure state leaves to the screen. */
class ArtifactScreen implements Component {
  private listTop = 0;
  private readerTop = 0;
  /** A step that runs, such as `Reading the artifacts...`, or null. Keys wait until it ends. */
  private busy: string | null = null;
  /** True after a page key, so the next draw puts the cursor row at the top and the text moves a whole page. */
  private paged = false;
  /** What a running list read still does, such as `Reading 12 more sessions...`, or null. Keys keep working meanwhile. */
  private loading: string | null = null;
  /** Counts list reads, so rows from a read that `r` replaced are dropped. */
  private listRead = 0;
  /** True once the overlay closed. Reads that still run only fill the reader's kept cards. */
  private closed = false;

  constructor(
    private readonly tui: TUI,
    private readonly theme: Theme,
    private screen: Screen,
    private readonly deps: ScreenDeps,
    private readonly done: () => void,
  ) {}

  /** Starts a list read whose rows replace the list as they arrive, and returns this screen. */
  startList(fresh: boolean): this {
    this.listRead += 1;
    const read = this.listRead;
    this.loading = "Reading the sessions...";
    const show = (progress: ListProgress): void => {
      const isCurrent = read === this.listRead && !this.closed;
      if (isCurrent) this.showProgress(progress);
    };
    void this.deps.readList(show, fresh).finally(() => {
      if (read !== this.listRead) return;
      this.loading = null;
      this.tui.requestRender();
    });
    this.tui.requestRender();
    return this;
  }

  /** Puts a list read's rows on the screen, keeping the selected row, or shows its failure. */
  private showProgress(progress: ListProgress): void {
    const { list } = progress;
    const left = progress.sessionsLeft === 1 ? "1 more session" : `${progress.sessionsLeft} more sessions`;
    this.loading = progress.sessionsLeft > 0 ? `Reading ${left}...` : null;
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

  invalidate(): void {}

  /** Returns exactly the terminal's row count of lines, none wider than `width`. */
  render(width: number): string[] {
    const height = Math.max(4, this.tui.terminal.rows);
    const lines = this.drawLines(width, height).map((line) => truncateToWidth(line, width, "~"));
    const blank = Array<string>(Math.max(0, height - lines.length)).fill("");
    return [...lines, ...blank].slice(0, height);
  }

  handleInput(data: string): void {
    // Two Escapes pressed quickly can arrive as one chunk, which no key matches.
    const isEscapeRun = data.length > 1 && /^\x1b+$/.test(data);
    if (isEscapeRun) {
      for (const escape of data) this.handleInput(escape);
      return;
    }
    const key = readKey(data);
    if (key === null) return;
    const isSending = this.screen.kind === "reader" && this.screen.doc.comment?.sending === true;
    if (this.busy !== null) {
      // Escape still closes during a slow list read, but never while a comment is being sent, so its result is seen.
      if (key.name === "escape" && !isSending) this.close();
      return;
    }
    const columns = Math.max(1, this.tui.terminal.columns - 1);
    const bodyRows = Math.max(1, this.tui.terminal.rows - 4);
    const isReading = this.screen.kind === "reader" && this.screen.doc.comment === null;
    this.paged = isReading && isPageKey(key);
    const { screen, effect } = pressScreenKey(this.screen, key, { columns, rows: bodyRows });
    this.screen = screen;
    void this.runEffect(effect);
    this.tui.requestRender();
  }

  /** Runs what a key asked for, and shows its result. */
  private async runEffect(effect: Effect): Promise<void> {
    if (effect.kind === "close") return this.close();
    if (effect.kind === "none") return;
    if (effect.kind === "reload") {
      this.listTop = 0;
      this.screen = { kind: "list", list: makeListState([]) };
      this.startList(true);
      return;
    }
    if (effect.kind === "load") {
      await this.runWhileBusy("Opening the artifact...", async () => {
        if (this.screen.kind !== "list" || effect.artifact.source.kind !== "file") return;
        const read = await this.deps.load(effect.artifact);
        // Rows may have arrived while the file was read.
        const list = this.screen.kind === "list" ? this.screen.list : makeListState([]);
        if (read.ok) {
          this.readerTop = 0;
          const fileName = basename(effect.artifact.source.path);
          this.screen = openReader(list, effect.session, effect.artifact, fileName, read.lines);
        } else {
          const readError = { session: effect.session, artifact: effect.artifact, message: read.message };
          this.screen = { kind: "list", list: { ...list, readError } };
        }
      });
      return;
    }
    await this.runWhileBusy("Sending the comment...", async () => {
      const result = await this.deps.send(effect.target);
      if (this.screen.kind === "reader") this.screen = { ...this.screen, doc: applySendResult(this.screen.doc, result) };
    });
  }

  /** Runs `step` with `words` shown, then draws again. */
  private async runWhileBusy(words: string, step: () => Promise<void>): Promise<void> {
    this.busy = words;
    this.tui.requestRender();
    try {
      await step();
    } finally {
      this.busy = null;
      this.tui.requestRender();
    }
  }

  /** Returns the lines of the current screen, before they are cut to the width. */
  private drawLines(width: number, height: number): string[] {
    const screen = this.screen;
    if (screen.kind === "failure") return this.drawFailure(screen.step, screen.message, width);
    if (screen.kind === "list") return this.drawList(screen.list, width, height);
    if (screen.doc.comment !== null) return this.drawComment(screen.doc, screen.doc.comment, width, height);
    return this.drawReader(screen.doc, width, height);
  }

  /** Paints headings in the accent color of Pi's theme. */
  private paintAccent(text: string): string {
    return this.theme.fg("accent", text);
  }

  /** The screen that names a failed list read. */
  private drawFailure(step: string, message: string, width: number): string[] {
    const why = `${STEP_NAMES[step] ?? step}: ${message}`;
    return [
      this.paintAccent("Artifacts"),
      "",
      paint("problem", "Could not read the artifacts"),
      ...wrapPlain(why, width).map((line) => paint("problem", line)),
      "",
      paint("quiet", this.busy ?? "r retry  esc close"),
    ];
  }

  /** The list of each session's artifacts, scrolled so the selected row stays in view. */
  private drawList(list: ListState, width: number, height: number): string[] {
    const artifactCount = list.rows.filter((row) => row.kind === "artifact").length;
    const sessionCount = list.rows.length - artifactCount;
    if (artifactCount === 0 && this.loading !== null) {
      return [this.paintAccent("Artifacts"), "", paint("quiet", this.loading), "", paint("quiet", "esc close")];
    }
    if (artifactCount === 0) {
      return [
        this.paintAccent("Artifacts"),
        "",
        paint("quiet", "No session artifacts"),
        ...wrapPlain("No session's card or report names a plan, design doc or research note yet.", width).map((line) => paint("quiet", line)),
        "",
        paint("quiet", this.busy ?? "r reload  esc close"),
      ];
    }
    const sessions = sessionCount === 1 ? "1 session" : `${sessionCount} sessions`;
    const header = this.paintAccent(`Artifacts  ${artifactCount} in ${sessions}`);
    const readError = list.readError === null ? [] : wrapPlain(list.readError.message, width).map((line) => paint("problem", line));
    const retryKey = list.readError === null ? "r reload" : "r retry";
    const keys = this.busy === null ? ["j/k move  enter read", `${retryKey}  esc close`] : [this.busy];
    const loading = this.loading === null ? [] : [paint("waits", this.loading)];
    const footer = [...readError, ...loading, ...keys.map((line) => paint("quiet", line))];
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
    this.listTop = keepInView(this.listTop, first, selectedLast, bodyRows);
    return [header, ...body.slice(this.listTop, this.listTop + bodyRows), ...footer];
  }

  /** One list row, a session heading or an artifact with its kind and its label wrapped under the label. */
  private drawListRow(row: ListRow, isSelected: boolean, width: number): string[] {
    if (row.kind === "session") return [this.paintAccent(row.card === null ? row.name : `${row.name}  ${row.card}`)];
    const { artifact } = row;
    const isMissing = artifact.source.kind === "missing";
    const label = artifact.source.kind === "missing" ? `missing: ${artifact.source.reason}  ${artifact.label}` : artifact.label;
    const marker = isSelected ? "> " : "  ";
    const head = `${marker}${artifact.kind.padEnd(LABEL_COLUMN - 2)}`;
    const labelRows = wrapPlain(label, Math.max(1, width - LABEL_COLUMN));
    const kind = isMissing ? "problem" : isSelected ? "works" : null;
    return labelRows.map((text, at) => {
      const prefix = at === 0 ? head : " ".repeat(LABEL_COLUMN);
      return kind === null ? prefix + text : paint(kind, prefix + text);
    });
  }

  /** The reader, with a title and the line position, the wrapped text with the cursor row marked, and the keys. */
  private drawReader(doc: OpenArtifact, width: number, height: number): string[] {
    const rows = wrapSourceLines(doc.lines, width - 1);
    const position = `L ${doc.cursor.line}/${doc.lines.length}`;
    const title = truncateToWidth(`${doc.artifact.kind}  ${doc.artifact.label}`, Math.max(1, width - position.length - 2), "~");
    const gap = " ".repeat(Math.max(1, width - title.length - position.length));
    const notice = doc.notice === null ? [] : wrapPlain(doc.notice, width).map((line) => paint("done", line));
    const keys = this.busy === null ? ["j/k scroll  space/b page", "c comment  f file note  esc list"] : [this.busy];
    const footer = [...notice, ...keys.map((line) => paint("quiet", line))];
    const bodyRows = Math.max(1, height - 1 - footer.length);
    const cursor = findRowIndex(rows, doc.cursor);
    if (this.paged) this.readerTop = Math.min(cursor, Math.max(0, rows.length - bodyRows));
    this.paged = false;
    this.readerTop = keepInView(this.readerTop, cursor, cursor, bodyRows);
    const body = rows.slice(this.readerTop, this.readerTop + bodyRows).map((row, at) => {
      const isCursor = this.readerTop + at === cursor;
      const text = truncateToWidth(row.text, width - 1, "~");
      return (isCursor ? paint("waits", ">") : " ") + text;
    });
    return [this.paintAccent(title) + gap + this.paintAccent(position), ...body, ...footer];
  }

  /** The comment box, with the draft, and after a failed send the hub's line and what the user can do. */
  private drawComment(doc: OpenArtifact, box: CommentBox, width: number, height: number): string[] {
    const scope = box.scope.kind === "line" ? `L${box.scope.line}` : "whole file";
    // Wrapped, so a long session name never hides the scope.
    const top = wrapPlain(`To ${doc.session} · ${doc.artifact.kind} · ${scope}`, width).map((line) => this.paintAccent(line));
    const failure = box.sendFailure;
    let help: string[];
    if (box.sending) help = [paint("quiet", this.busy ?? "Sending the comment...")];
    else if (failure?.outcome === "not-sent") {
      top.unshift(this.paintAccent("Comment not sent"));
      help = [
        ...wrapPlain(failure.line, width).map((line) => paint("problem", line)),
        paint("held", "Your draft is still here."),
        paint("held", "It is read-only until you press e."),
        paint("quiet", "r retry  e edit  esc reader"),
      ];
    } else if (failure !== null) {
      top.unshift(this.paintAccent("Comment may not be sent"));
      help = [
        ...wrapPlain(failure.line, width).map((line) => paint("waits", line)),
        paint("held", "Your draft is still here."),
        paint("held", "Do not send it again yet."),
        paint("quiet", "e edit  esc reader"),
      ];
    } else {
      help = [paint("works", "Enter send  \\+Enter newline"), paint("quiet", "esc cancel  backspace edits")];
    }
    const cursorMark = box.editable ? "_" : "";
    const draft = (box.text + cursorMark).split("\n").flatMap((line) => wrapPlain(line, width));
    // A long draft shows its end, where the user types.
    const room = Math.max(1, height - top.length - help.length - 1);
    return [...top, ...draft.slice(-room), "", ...help];
  }
}

/** Wraps plain text at spaces to `width`, as the reader does, with each row no wider than `width`. */
function wrapPlain(text: string, width: number): string[] {
  return wrapSourceLines([text], width).map((row) => row.text);
}

/** Reports whether a key pages the reader, as space, `b`, Page Down and Page Up do. */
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
