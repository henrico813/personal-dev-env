/**
 * The `/artifacts` screen for a host without Pi, such as OpenCode. It
 * has the keys and rows of regent's Pi screen (artifact-screen.ts), but
 * draws each row as colored parts that the host paints, and shows an
 * artifact's markdown source wrapped at spaces. Each key goes to
 * `pressScreenKey` in artifacts.ts, and the effect it returns runs here.
 * Start with `ArtifactPanel`.
 */
import { basename } from "node:path";
import type { ScreenDeps } from "./artifact-service.ts";
import type { ListProgress } from "./artifact-source.ts";
import {
  type Artifact,
  applySendResult,
  type CommentBox,
  type Decision,
  type DocKey,
  type Effect,
  findRowIndex,
  keepInView,
  listDocPages,
  type ListRow,
  type ListState,
  makeListState,
  makeSendNotice,
  type Notice,
  type OpenArtifact,
  openReader,
  pressScreenKey,
  refreshListState,
  type Screen,
  showReaderPage,
  type Viewport,
  type WrappedRow,
  cellWidth,
  wrapSourceLines,
} from "./artifacts.ts";

/** A theme color the host maps to its own, as regent maps Pi's. */
export type PanelColor = "text" | "muted" | "dim" | "accent" | "border" | "success" | "error" | "warning";

/** Text in one color. */
export interface Part {
  text: string;
  color: PanelColor;
  bold?: boolean;
}

/** One screen row, as parts from left to right. */
export type PanelLine = Part[];

/** The screen's size in columns and rows. */
export interface PanelSize {
  columns: number;
  rows: number;
}

/** Columns before an artifact's label in the list, as in `> ✓ research `. */
const LABEL_COLUMN = 13;

/** Rows the reader's title and its two key rows take. */
const READER_FRAME_ROWS = 3;

/** The words each failed step puts before its message. */
const STEP_NAMES: Record<string, string> = {
  sessions: "the session list",
  run: "the run folder",
  list: "the artifact list",
};

/** A screen's rows, the body from the top and the footer that stays on the bottom rows. */
interface Drawn {
  body: PanelLine[];
  footer: PanelLine[];
}

/**
 * The screen's state between keys. It holds what shows, where the list and the
 * reader are scrolled to, and the step that runs. `changed` runs after
 * each change, so the host draws again.
 */
export class ArtifactPanel {
  private screen: Screen = { kind: "list", list: makeListState([]) };
  private listTop = 0;
  private readerTop = 0;
  /** A step that runs, such as `Sending the comment...`, or null. Keys wait until it ends. */
  private busy: string | null = null;
  /** False while a send runs, so Escape waits and the user sees the send's result. */
  private busyCanClose = true;
  /** True after a page key, so the next draw puts the cursor row, or the list's selected row, at the top. */
  private paged = false;
  /** What a running list read still does, such as `Reading 12 more sessions...`, or null. Keys keep working meanwhile. */
  private loading: string | null = null;
  /** Counts list reads, so rows from a read that `r` replaced are dropped. */
  private listRead = 0;
  /** True once the screen closed. Reads that still run only fill the reader's kept cards. */
  closed = false;

  private readonly deps: ScreenDeps;
  private readonly changed: () => void;
  private readonly close: () => void;

  constructor(deps: ScreenDeps, changed: () => void, close: () => void) {
    this.deps = deps;
    this.changed = changed;
    this.close = close;
  }

  /** Starts a list read whose rows replace the list as they arrive. `fresh` reads every card again. */
  startList(fresh: boolean): void {
    this.listRead += 1;
    const read = this.listRead;
    this.loading = "Reading the sessions...";
    const show = (progress: ListProgress): void => {
      if (read === this.listRead && !this.closed) this.showProgress(progress);
    };
    void this.deps
      .readList(show, fresh)
      .catch((error: unknown) => show({ list: { ok: false, step: "list", message: String(error) }, sessionsLeft: 0 }))
      .finally(() => {
        if (read !== this.listRead) return;
        this.loading = null;
        this.changed();
      });
    this.changed();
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
    this.changed();
  }

  /** Closes the screen. */
  private finish(): void {
    this.closed = true;
    this.close();
  }

  /** Applies one key, unless a step runs. `size` is the screen's size now. */
  press(key: DocKey, size: PanelSize): void {
    if (this.busy !== null) {
      // Escape still closes during a slow read, but never while a send runs, so its result is seen.
      if (key.name === "escape" && this.busyCanClose) this.finish();
      return;
    }
    const viewport: Viewport = { rows: measureReaderRows(size.rows), layOut: (lines) => layOutReader(lines, size.columns) };
    const isScrolling = (this.screen.kind === "reader" && this.screen.doc.comment === null) || this.screen.kind === "list";
    this.paged = isScrolling && isPageKey(key);
    const { screen, effect } = pressScreenKey(this.screen, key, viewport);
    this.screen = screen;
    void this.runEffect(effect);
    this.changed();
  }

  /** Runs what a key asked for, and shows its result. */
  private async runEffect(effect: Effect): Promise<void> {
    if (effect.kind === "close") return this.finish();
    // This screen has no editor key, so `edit` never comes.
    if (effect.kind === "none" || effect.kind === "edit") return;
    if (effect.kind === "reload") {
      this.listTop = 0;
      this.screen = { kind: "list", list: makeListState([]) };
      this.startList(true);
      return;
    }
    if (effect.kind === "load") return this.openArtifact(effect.session, effect.artifact);
    if (effect.kind === "turn") return this.turnPage(effect.page, effect.artifact);
    if (effect.kind === "decide") {
      const words = effect.target.decision === "approved" ? "Sending the approval..." : "Sending the rejection...";
      await this.runWhileBusy(words, false, async () => {
        const result = await this.deps.decide(effect.target, effect.artifact);
        this.showNotice(makeSendNotice(result));
      });
      return;
    }
    await this.runWhileBusy("Sending the comment...", false, async () => {
      const result = await this.deps.send(effect.target);
      if (this.screen.kind === "reader") this.screen = { ...this.screen, doc: applySendResult(this.screen.doc, result) };
    });
  }

  /** Reads an artifact and opens the reader on it, or names the failed read under the list. */
  private async openArtifact(session: string, artifact: Artifact): Promise<void> {
    await this.runWhileBusy("Opening the artifact...", true, async () => {
      if (this.screen.kind !== "list" || artifact.source.kind !== "file") return;
      const read = await this.deps.load(artifact);
      // Rows may have arrived while the file was read.
      const list = this.screen.kind === "list" ? this.screen.list : makeListState([]);
      if (read.ok) {
        this.readerTop = 0;
        this.screen = openReader(list, session, artifact, basename(artifact.source.path), read.lines);
      } else {
        this.screen = { kind: "list", list: { ...list, readError: { session, artifact, message: read.message } } };
      }
    });
  }

  /** Reads another page of the open doc and shows it from the top, or names the failed read under the page shown. */
  private async turnPage(page: number, artifact: Artifact): Promise<void> {
    await this.runWhileBusy("Opening the page...", true, async () => {
      if (artifact.source.kind !== "file") return;
      const fileName = basename(artifact.source.path);
      const read = await this.deps.load(artifact);
      if (this.screen.kind !== "reader") return;
      const doc = this.screen.doc;
      if (!read.ok) {
        this.screen = { ...this.screen, doc: { ...doc, notice: { text: read.message, tone: "problem" } } };
        return;
      }
      this.readerTop = 0;
      this.screen = { ...this.screen, doc: showReaderPage(doc, page, fileName, read.lines) };
    });
  }

  /** Shows a notice under the list or the reader, whichever is open. */
  private showNotice(notice: Notice): void {
    const screen = this.screen;
    if (screen.kind === "list") this.screen = { ...screen, list: { ...screen.list, notice } };
    if (screen.kind === "reader") this.screen = { ...screen, doc: { ...screen.doc, notice } };
    this.changed();
  }

  /** Runs `step` with `words` shown, then draws again. `canClose` lets Escape close the screen meanwhile. */
  private async runWhileBusy(words: string, canClose: boolean, step: () => Promise<void>): Promise<void> {
    this.busy = words;
    this.busyCanClose = canClose;
    this.changed();
    try {
      await step();
    } catch (error) {
      this.showNotice({ text: String(error), tone: "problem" });
    } finally {
      this.busy = null;
      this.changed();
    }
  }

  /**
   * Returns exactly `size.rows` lines, none wider than `size.columns`.
   * The footer takes the bottom rows and the body is cut to fit above it.
   */
  draw(size: PanelSize): PanelLine[] {
    const width = Math.max(1, size.columns);
    const height = Math.max(1, size.rows);
    const { body, footer } = this.drawLines(width, height);
    const shownFooter = footer.slice(-height);
    const room = height - shownFooter.length;
    const top = body.slice(0, room);
    const gap: PanelLine[] = Array.from({ length: room - top.length }, () => []);
    return [...top, ...gap, ...shownFooter].map((line) => cutLine(line, width));
  }

  /** Returns the rows of the current screen, before they are cut to the width. */
  private drawLines(width: number, height: number): Drawn {
    const screen = this.screen;
    if (screen.kind === "failure") return this.drawFailure(screen.step, screen.message, width);
    if (screen.kind === "list") return this.drawList(screen.list, width, height);
    if (screen.doc.comment !== null) return this.drawComment(screen.doc, screen.doc.comment, width, height);
    return this.drawReader(screen.doc, width, height);
  }

  /** The keys row, or the running step in its place. */
  private drawKeyRows(rows: [string, string][][]): PanelLine[] {
    if (this.busy !== null) return [[{ text: this.busy, color: "muted" }]];
    return rows.map(drawKeys);
  }

  /** The screen that names a failed list read. */
  private drawFailure(step: string, message: string, width: number): Drawn {
    const why = `${STEP_NAMES[step] ?? step}: ${message}`;
    return {
      body: [drawTitle([heading("Artifacts")], "", width), [{ text: "Could not read the artifacts", color: "error" }], ...paintWrapped(why, width, "error")],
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
    const sessionCount = new Set(artifactRows.map((row) => row.session)).size;
    const loading: PanelLine[] = this.loading === null ? [] : [[{ text: this.loading, color: "muted" }]];
    if (artifactCount === 0) {
      const title = drawTitle([heading("Artifacts")], "", width);
      const why = "A plan, design doc or research note shows here until you approve or reject it, or its card is done.";
      const body = this.loading === null ? [title, [{ text: "No artifacts to review", color: "muted" as const }], ...paintWrapped(why, width, "muted")] : [title];
      return { body, footer: [...loading, ...this.drawKeyRows([[["r", "reload"], ["esc", "close"]]])] };
    }
    const sessions = sessionCount === 1 ? "1 session" : `${sessionCount} sessions`;
    const place = list.rows.slice(0, list.selected + 1).filter((row) => row.kind === "artifact").length;
    const header = drawTitle([heading("Artifacts")], `${place}/${artifactCount} · ${sessions}`, width);
    const readError = list.readError === null ? [] : paintWrapped(list.readError.message, width, "error");
    const notice = list.notice === null ? [] : drawNotice(list.notice, width);
    const retryKey = list.readError === null ? "reload" : "retry";
    const keys = this.drawKeyRows([
      [["y", "approve"], ["n", "reject"], ["r", retryKey]],
      [["j/k space/b", "move"], ["enter", "read"], ["esc", "close"]],
    ]);
    const footer = [...readError, ...notice, ...loading, ...keys];
    const bodyRows = Math.max(1, height - 1 - footer.length);
    const body: PanelLine[] = [];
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
   * mark, its kind and its label wrapped under the label.
   */
  private drawListRow(row: ListRow, isSelected: boolean, width: number): PanelLine[] {
    if (row.kind === "session") {
      const card: PanelLine = row.card === null ? [] : [{ text: `  ${row.card}`, color: "muted" }];
      return [[{ text: row.name, color: "text", bold: true }, ...card]];
    }
    const { artifact } = row;
    const isMissing = artifact.source.kind === "missing";
    const label = artifact.source.kind === "missing" ? `missing: ${artifact.source.reason}  ${artifact.label}` : artifact.label;
    const decision = this.deps.findMark(artifact);
    const marker: Part = isSelected ? { text: "> ", color: "accent" } : { text: "  ", color: "text" };
    const mark: PanelLine = decision === undefined ? [{ text: "  ", color: "text" }] : [drawMark(decision), { text: " ", color: "text" }];
    const labelColor = pickLabelColor(isMissing, isSelected, decision);
    const kind: Part = { text: artifact.kind.padEnd(LABEL_COLUMN - 4), color: isMissing || isSelected ? labelColor : "muted" };
    const labelRows = wrapPlain(label, Math.max(1, width - LABEL_COLUMN));
    return labelRows.map((text, at) => {
      const prefix: PanelLine = at === 0 ? [marker, ...mark, kind] : [{ text: " ".repeat(LABEL_COLUMN), color: "text" }];
      return [...prefix, { text, color: labelColor }];
    });
  }

  /**
   * The reader, with a title and the line position, the text with the
   * cursor row marked, and the keys. A doc with part pages shows its
   * page before the line, as in `p 2/9 · L 1/40`.
   */
  private drawReader(doc: OpenArtifact, width: number, height: number): Drawn {
    const rows = layOutReader(doc.lines, width);
    const pages = listDocPages(doc.artifact);
    const shown = pages[doc.page] ?? doc.artifact;
    // The mark is the doc's, since `y` and `n` decide the whole doc on every page.
    const decision = this.deps.findMark(doc.artifact);
    const mark: PanelLine = decision === undefined ? [] : [drawMark(decision), { text: " ", color: "text" }];
    const page = pages.length > 1 ? `p ${doc.page + 1}/${pages.length} · ` : "";
    const title = drawTitle([...mark, heading(`${shown.kind}  ${makePageLabel(doc.artifact, shown)}`)], `${page}L ${doc.cursor.line}/${doc.lines.length}`, width);
    const notice = doc.notice === null ? [] : drawNotice(doc.notice, width);
    const keys = this.drawKeyRows([
      [["y", "approve"], ["n", "reject"], ["esc", "back"]],
      [["j/k space/b", "move"], ["c/f", "line/file note"]],
    ]);
    const footer = [...notice, ...keys];
    const bodyRows = Math.max(1, height - 1 - footer.length);
    const cursor = findRowIndex(rows, doc.cursor);
    const lastTop = Math.max(0, rows.length - bodyRows);
    if (this.paged) this.readerTop = Math.min(cursor, lastTop);
    this.paged = false;
    this.readerTop = keepInView(Math.min(this.readerTop, lastTop), cursor, cursor, bodyRows);
    const body = rows.slice(this.readerTop, this.readerTop + bodyRows).map((row, at): PanelLine => {
      const isCursor = this.readerTop + at === cursor;
      return [isCursor ? { text: ">", color: "accent" } : { text: " ", color: "text" }, { text: row.text, color: "text" }];
    });
    return { body: [title, ...body], footer };
  }

  /** The comment box, with the draft, and after a failed send the hub's line and what the user can do. */
  private drawComment(doc: OpenArtifact, box: CommentBox, width: number, height: number): Drawn {
    const scope = box.scope.kind === "line" ? `L${box.scope.line}` : "whole file";
    // Wrapped, so a long session name never hides the scope.
    const top: PanelLine[] = wrapPlain(`To ${doc.session} · ${doc.artifact.kind} · ${scope}`, width).map((line) => [heading(line)]);
    const failure = box.sendFailure;
    let help: PanelLine[];
    if (box.sending) help = [[{ text: this.busy ?? "Sending the comment...", color: "muted" }]];
    else if (failure?.outcome === "not-sent") {
      top.unshift([{ text: "Comment not sent", color: "error" }]);
      help = [
        ...paintWrapped(failure.line, width, "error"),
        [{ text: "Your draft is still here.", color: "warning" }],
        [{ text: "It is read-only until you press e.", color: "warning" }],
        drawKeys([["r", "retry"], ["e", "edit"], ["esc", "reader"]]),
      ];
    } else if (failure !== null) {
      top.unshift([{ text: "Comment may not be sent", color: "warning" }]);
      help = [
        ...paintWrapped(failure.line, width, "warning"),
        [{ text: "Your draft is still here.", color: "warning" }],
        [{ text: "Do not send it again yet.", color: "warning" }],
        drawKeys([["e", "edit"], ["esc", "reader"]]),
      ];
    } else {
      help = [drawKeys([["enter", "send"], ["\\+enter", "new line"]]), drawKeys([["esc", "cancel"], ["backspace", "edits"]])];
    }
    const cursorMark = box.editable ? "_" : "";
    const draft: PanelLine[] = (box.text + cursorMark)
      .split("\n")
      .flatMap((line) => wrapPlain(line, width))
      .map((line) => [{ text: line, color: "text" }]);
    // A long draft shows its end, where the user types.
    const room = Math.max(1, height - top.length - help.length - 1);
    return { body: [...top, ...draft.slice(-room)], footer: [[], ...help] };
  }
}

/**
 * Turns a key event into a key the screens use, or null for one they do
 * not. `name` and `sequence` are as OpenTUI reports them, such as
 * `{ name: "return", sequence: "\r" }`. A ctrl or meta chord is null, so
 * the host keeps its own keys, such as ctrl+c.
 *
 * @example
 * readKeyEvent({ name: "j", sequence: "j" }) // { name: "text", text: "j" }
 */
export function readKeyEvent(event: { name?: string; sequence?: string; ctrl?: boolean; meta?: boolean }): DocKey | null {
  const named: Record<string, DocKey> = {
    escape: { name: "escape" },
    return: { name: "enter" },
    enter: { name: "enter" },
    backspace: { name: "backspace" },
    up: { name: "up" },
    down: { name: "down" },
    pageup: { name: "pageUp" },
    pagedown: { name: "pageDown" },
  };
  const found = named[event.name ?? ""];
  if (found !== undefined) return found;
  if (event.ctrl === true || event.meta === true) return null;
  const text = (event.sequence ?? "").replace(/\r?\n/g, " ");
  const isPrintable = text !== "" && !/[\x00-\x1f\x7f]/.test(text);
  return isPrintable ? { name: "text", text } : null;
}

/** Returns the reader's body rows, the screen's height without its title and key rows. */
function measureReaderRows(rows: number): number {
  return Math.max(1, rows - READER_FRAME_ROWS);
}

/** Wraps an artifact's lines for the reader, one column narrower than the screen for the cursor mark. */
function layOutReader(lines: string[], columns: number): WrappedRow[] {
  const rows = wrapSourceLines(lines, Math.max(1, columns - 1));
  return rows.length === 0 ? [{ text: "", sourceLine: 1 }] : rows;
}

/** The bold accent title text. */
function heading(text: string): Part {
  return { text, color: "accent", bold: true };
}

/** A title row, as in `─ Artifacts ──── 1/3 · 2 sessions ─`. */
function drawTitle(left: PanelLine, right: string, width: number): PanelLine {
  const tail = right === "" ? 0 : right.length + 3;
  const room = Math.max(1, width - 3 - tail - 1);
  const title = cutLine(left, room);
  const fill = Math.max(1, width - 3 - measureLine(title) - tail);
  const end: PanelLine = right === "" ? [] : [{ text: " ", color: "border" }, { text: right, color: "muted" }, { text: " ─", color: "border" }];
  return [{ text: "─ ", color: "border" }, ...title, { text: ` ${"─".repeat(fill)}`, color: "border" }, ...end];
}

/** Key hints, each key dim and its words muted, as in `y approve  n reject`. */
function drawKeys(pairs: [string, string][]): PanelLine {
  return pairs.flatMap(([key, words], at): PanelLine => [
    { text: at === 0 ? key : `  ${key}`, color: "dim" },
    { text: ` ${words}`, color: "muted" },
  ]);
}

/** A notice wrapped to the width, green for a send that arrived and red for a failure. */
function drawNotice(notice: Notice, width: number): PanelLine[] {
  return paintWrapped(notice.text, width, notice.tone === "done" ? "success" : "error");
}

/** The mark of a decision, a green check or a red cross. */
function drawMark(decision: Decision): Part {
  return decision === "approved" ? { text: "✓", color: "success" } : { text: "✗", color: "error" };
}

/** Returns a label's color, by whether its row is missing, selected, approved or rejected. */
function pickLabelColor(isMissing: boolean, isSelected: boolean, decision: Decision | undefined): PanelColor {
  if (isMissing) return "warning";
  if (isSelected) return "accent";
  if (decision === "approved") return "success";
  if (decision === "rejected") return "error";
  return "text";
}

/** Returns the label the reader's title shows for a page, a part page's own name without its doc's, such as `UI` for `Retry - UI`. */
function makePageLabel(doc: Artifact, page: Artifact): string {
  const partPrefix = `${doc.label} - `;
  return page.label.startsWith(partPrefix) ? page.label.slice(partPrefix.length) : page.label;
}

/** Wraps plain text at spaces to `width`, with each row no wider than `width`. */
function wrapPlain(text: string, width: number): string[] {
  return wrapSourceLines([text], width).map((row) => row.text);
}

/** Wraps plain text and paints each row in one color. */
function paintWrapped(text: string, width: number, color: PanelColor): PanelLine[] {
  return wrapPlain(text, width).map((line) => [{ text: line, color }]);
}

/** Counts the terminal columns a line takes. */
function measureLine(line: PanelLine): number {
  return line.reduce((sum, part) => sum + cellWidth(part.text), 0);
}

/** Cuts a line to `width` columns, with `~` as the last one when it cut text. */
function cutLine(line: PanelLine, width: number): PanelLine {
  if (measureLine(line) <= width) return line;
  const kept: PanelLine = [];
  let room = width - 1;
  for (const part of line) {
    if (room <= 0) break;
    let text = "";
    for (const char of part.text) {
      const cells = cellWidth(char);
      if (cells > room) {
        room = 0;
        break;
      }
      text += char;
      room -= cells;
    }
    kept.push({ ...part, text });
  }
  const last = kept.at(-1);
  kept.push({ text: "~", color: last?.color ?? "text" });
  return kept;
}

/** Reports whether a key pages the list or the reader, as space, `b`, Page Down and Page Up do. */
function isPageKey(key: DocKey): boolean {
  if (key.name === "text") return key.text === " " || key.text === "b";
  return key.name === "pageUp" || key.name === "pageDown";
}
