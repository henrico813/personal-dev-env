/**
 * Pure state for `/artifacts`, with the artifact types, the list rows, word
 * wrapping, the key rules, the comment and decision messages and `hub send`
 * results. It imports nothing from Pi, so `node --test` loads it directly.
 * Start with `pressScreenKey`, which every key goes through.
 */
import { basename } from "node:path";

/** A kind of vault note that a session's card or reports link or name. */
export type ArtifactKind = "plan" | "design" | "research";

/** One note that a session's card or reports link or name. */
export interface Artifact {
  kind: ArtifactKind;
  /** The note name, without a `DESIGN-` or `RESEARCH-` prefix. */
  label: string;
  /**
   * Where the file is, or why the row cannot be opened. `modified` is the
   * file's last change in milliseconds since 1970, which each list read
   * gets from `stat`. It is left out when `stat` failed.
   */
  source: { kind: "file"; path: string; modified?: number } | { kind: "missing"; reason: string };
  /**
   * A design doc's or research note's part pages, such as `Retry - UI`,
   * in the order its main page links them. They have no row of their
   * own and do not count; the reader shows them after the main page.
   * For a doc's row, `modified` is the newest change of any of its pages.
   */
  parts?: Artifact[];
}

/** A session with the notes its card or reports link or name. */
export interface SessionArtifacts {
  name: string;
  card: string | null;
  artifacts: Artifact[];
}

/** The step that stopped the list, which the failure screen names. */
export type FailureStep = "run" | "sessions" | "list";

/** A read that stopped the list. A failure is never shown as an empty list. */
export interface Failure {
  ok: false;
  step: FailureStep;
  message: string;
}

/** Either every session with its artifacts, or the read that failed. */
export type ArtifactList = { ok: true; sessions: SessionArtifacts[] } | Failure;

/** A link such as `[[DESIGN-Retry uploads|design]]`, in any section of a card. */
const DOC_LINK = /\[\[((?:DESIGN|RESEARCH)-[^\]|#\\\n]+)/g;
/** A name in quotes or backticks, such as `"RESEARCH-Retry limits.md"`, in a card's Log or a report. */
const LOG_DOC_NAME = /["`]((?:DESIGN|RESEARCH)-[^"`\n]+?)(?:\.md)?["`]/g;
/**
 * A file name after a slash or a space, such as the end of
 * `/notes/RESEARCH-Retry limits.md`. A name stops before another prefix,
 * so `DESIGN-A and RESEARCH-B.md` gives only `RESEARCH-B`.
 */
const DOC_FILE = /(?:^|[\s/(])((?:DESIGN|RESEARCH)-(?:(?!(?:DESIGN|RESEARCH)-)[^\n"`/\\\]|#])+?)\.md\b/gm;

/**
 * Returns each distinct design or research note name a card links in
 * any section, or names in quotes in its Log, in the card's order. The
 * Log may name a note without a link, since `card note` writes plain text.
 */
export function parseDocNames(sections: Record<string, string>): string[] {
  const names = Object.entries(sections).flatMap(([heading, text]) => {
    const linked = [...text.matchAll(DOC_LINK)].map((match) => match[1].trim());
    const named = heading === "Log" ? [...text.matchAll(LOG_DOC_NAME)].map((match) => match[1].trim()) : [];
    return [...linked, ...named];
  });
  return [...new Set(names)];
}

/**
 * Returns each distinct design or research note name a session's report
 * names, in the order the text first names it. A report may link a
 * note, quote its name, or give its full path, such as `Research note
 * written: /vault/Projects/RESEARCH-Retry limits.md`.
 */
export function parseReportNoteNames(text: string): string[] {
  const found = [DOC_LINK, LOG_DOC_NAME, DOC_FILE].flatMap((pattern) =>
    [...text.matchAll(pattern)].map((match) => ({ at: match.index, name: match[1].trim() })),
  );
  found.sort((a, b) => a.at - b.at);
  return [...new Set(found.map((note) => note.name))];
}

/** Returns a note's kind from its name prefix, such as `design` for `DESIGN-Retry uploads`. */
export function readNoteKind(name: string): ArtifactKind {
  if (name.startsWith("DESIGN-")) return "design";
  if (name.startsWith("RESEARCH-")) return "research";
  return "plan";
}

/** Returns a note name without its `DESIGN-` or `RESEARCH-` prefix, since the kind column shows it. */
export function makeNoteLabel(name: string): string {
  return name.replace(/^(?:DESIGN|RESEARCH)-/, "");
}

/**
 * Orders the part pages of a doc, such as `DESIGN-Retry - UI`, by where
 * the main page first links each one. Parts the main page never links
 * come last, by name.
 */
export function orderDocParts(parts: string[], mainLines: string[]): string[] {
  const mainText = mainLines.join("\n");
  const linkAt = (part: string): number => {
    const at = mainText.indexOf(`[[${part}`);
    return at === -1 ? Number.MAX_SAFE_INTEGER : at;
  };
  return [...parts].sort((a, b) => linkAt(a) - linkAt(b) || a.localeCompare(b));
}

/** Returns the note name in a card's plan link, such as `DEMO-12 Retry uploads` for `[[DEMO-12 Retry uploads|plan]]`. */
export function readPlanName(link: string): string {
  return link
    .replace(/^\[\[/, "")
    .replace(/\]\]$/, "")
    .replace(/[|#].*$/, "")
    .trim();
}

/** One row of the artifacts list. It is a session heading or an artifact under one. */
export type ListRow =
  | { kind: "session"; name: string; card: string | null }
  | { kind: "artifact"; session: string; artifact: Artifact };

/**
 * Flattens sessions into rows, the most recently changed file first, with
 * a session heading above each run of one session's rows. A session can
 * get several headings. Missing rows come last, in the sessions' order.
 */
export function flattenSessions(sessions: SessionArtifacts[]): ListRow[] {
  const changedAt = (artifact: Artifact): number => (artifact.source.kind === "file" ? (artifact.source.modified ?? -1) : -1);
  const items = sessions.flatMap((session) => session.artifacts.map((artifact) => ({ session, artifact })));
  // A stable sort, so rows that changed at the same time keep the sessions' order.
  items.sort((a, b) => changedAt(b.artifact) - changedAt(a.artifact));
  const rows: ListRow[] = [];
  for (const [at, { session, artifact }] of items.entries()) {
    const isNewRun = items[at - 1]?.session !== session;
    if (isNewRun) rows.push({ kind: "session", name: session.name, card: session.card });
    rows.push({ kind: "artifact", session: session.name, artifact });
  }
  return rows;
}

/** A saved approval or rejection of one file. */
export interface SavedDecision {
  decision: Decision;
  /** When the user decided, in milliseconds since 1970. */
  at: number;
  /** The file's last change when the user decided, or null when `stat` failed. */
  modified: number | null;
}

/**
 * Reports whether a saved decision still covers a file. An approval
 * covers it for good. A rejection covers it until the file changes, so
 * a file its agent revised waits on the user's review again.
 */
export function isStillDecided(saved: SavedDecision, modified: number | undefined): boolean {
  if (saved.decision === "approved") return true;
  return modified === undefined || modified === saved.modified;
}

/**
 * Leaves out each file that a saved decision still covers, so the list
 * holds only what waits on the user's review. `findSaved` gives the
 * decision on a path, or undefined. A decision made at `cutoff` or later
 * hides nothing, so a row the user decides while the screen is open
 * stays in view until the next list. Missing rows stay.
 */
export function keepWaitingArtifacts(
  sessions: SessionArtifacts[],
  findSaved: (path: string) => SavedDecision | undefined,
  cutoff = Number.POSITIVE_INFINITY,
): SessionArtifacts[] {
  const isWaiting = (artifact: Artifact): boolean => {
    if (artifact.source.kind !== "file") return true;
    const saved = findSaved(artifact.source.path);
    if (saved === undefined) return true;
    const isDecidedSinceCutoff = saved.at >= cutoff;
    const isCovered = isStillDecided(saved, artifact.source.modified);
    return isDecidedSinceCutoff || !isCovered;
  };
  return sessions.map((session) => ({ ...session, artifacts: session.artifacts.filter(isWaiting) }));
}

/** Counts the file rows of sessions, the number the yellow count shows. Missing rows do not count. */
export function countFileArtifacts(sessions: SessionArtifacts[]): number {
  return sessions.reduce((count, session) => count + session.artifacts.filter((artifact) => artifact.source.kind === "file").length, 0);
}

/** A line shown once under the list or the reader, such as the hub's answer to a send. The next key clears it. */
export interface Notice {
  text: string;
  tone: "done" | "problem";
}

/** The list screen's state. `readError` holds the artifact whose read failed, so `r` retries it. */
export interface ListState {
  rows: ListRow[];
  /** The index in `rows` of the selected artifact row, or -1 when the list is empty. */
  selected: number;
  /** True once the user moved the selection. Until then the newest artifact stays selected as rows arrive. */
  moved: boolean;
  readError: { session: string; artifact: Artifact; message: string } | null;
  notice: Notice | null;
}

/** Makes the list state with the first artifact selected. */
export function makeListState(sessions: SessionArtifacts[]): ListState {
  const rows = flattenSessions(sessions);
  return { rows, selected: rows.findIndex((row) => row.kind === "artifact"), moved: false, readError: null, notice: null };
}

/**
 * Puts newer rows in the list, as each card read ends. After the user
 * moved, it keeps the same artifact selected, so a row that arrives
 * above it never moves the user's place. Before that, or when the
 * selected row is gone, it selects the first artifact.
 */
export function refreshListState(list: ListState, sessions: SessionArtifacts[]): ListState {
  const fresh = makeListState(sessions);
  const old = list.rows[list.selected];
  const kept = { readError: list.readError, notice: list.notice, moved: list.moved };
  const isArtifactSelected = old?.kind === "artifact";
  if (!list.moved || !isArtifactSelected) return { ...fresh, ...kept };
  const isSameRow = (row: ListRow): boolean =>
    row.kind === "artifact" && row.session === old.session && row.artifact.label === old.artifact.label && row.artifact.kind === old.artifact.kind;
  const at = fresh.rows.findIndex(isSameRow);
  return { ...fresh, ...kept, selected: at === -1 ? fresh.selected : at };
}

/**
 * A key the screens use. `text` carries what a printable key typed, and
 * `editor` is Pi's external editor key, ctrl+g. `wheel` is a turn of the
 * mouse wheel or a swipe, in rendered rows, and a negative count scrolls up.
 */
export type DocKey =
  | { name: "up" | "down" | "pageUp" | "pageDown" | "enter" | "escape" | "backspace" | "editor" }
  | { name: "text"; text: string }
  | { name: "wheel"; rows: number };

/**
 * The reader's body height in rows, and how it lays out an artifact's
 * lines at the current width. The Pi screen renders markdown as Pi shows
 * agent output. The OpenCode panel and tests pass `wrapSourceLines`.
 */
export interface Viewport {
  rows: number;
  layOut(lines: string[]): WrappedRow[];
}

/** One row of wrapped text. */
export interface WrappedRow {
  text: string;
  /** One-based line number in the source file. */
  sourceLine: number;
}

/**
 * Wraps source lines at spaces. A line that fits keeps its spacing, so a
 * table or code line stays aligned. A word wider than `width`, such as a
 * long URL, is split over several rows, so no row is cut at the edge.
 */
export function wrapSourceLines(lines: string[], width: number): WrappedRow[] {
  const room = Math.max(1, width);
  return lines.flatMap((line, at) => wrapOneLine(line, room).map((text) => ({ text, sourceLine: at + 1 })));
}

/** Matches characters a terminal draws in no column, such as combining accents and zero-width joiners. */
const ZERO_WIDTH = /[\p{Mn}\p{Me}\p{Cf}]/u;

/** Matches characters a terminal draws two columns wide: CJK, Hangul, full-width forms and the common emoji blocks. */
const DOUBLE_WIDTH = /[ᄀ-ᅟ⺀-〾ぁ-㏿㐀-䶿一-鿿ꀀ-꓏가-힣豈-﫿︰-﹏＀-｠￠-￦\u{1F300}-\u{1F64F}\u{1F680}-\u{1F6FF}\u{1F900}-\u{1F9FF}\u{20000}-\u{3FFFD}]/u;

/** Counts the terminal columns `text` takes, such as 4 for `日本`. */
export function cellWidth(text: string): number {
  let cells = 0;
  for (const char of text) cells += ZERO_WIDTH.test(char) ? 0 : DOUBLE_WIDTH.test(char) ? 2 : 1;
  return cells;
}

/** Wraps one line into rows of at most `width` columns. */
function wrapOneLine(line: string, width: number): string[] {
  if (cellWidth(line) <= width) return [line];
  const indent = /^ */.exec(line)?.[0] ?? "";
  const words = line
    .slice(indent.length)
    .split(/ +/)
    .filter(Boolean)
    .flatMap((word) => splitWideWord(word, width));
  const rows: string[] = [];
  let row = indent.length < width / 2 ? indent : "";
  for (const word of words) {
    const isRowEmpty = row.trim() === "";
    const fitsAfterIndent = cellWidth(row) + cellWidth(word) <= width;
    const fits = cellWidth(row) + 1 + cellWidth(word) <= width;
    if (isRowEmpty) row = fitsAfterIndent ? row + word : word;
    else if (fits) row += ` ${word}`;
    else {
      rows.push(row);
      row = word;
    }
  }
  rows.push(row);
  return rows;
}

/** Cuts a word into pieces of at most `width` columns, such as a URL wider than the screen. */
function splitWideWord(word: string, width: number): string[] {
  const pieces: string[] = [];
  let piece = "";
  for (const char of word) {
    if (piece !== "" && cellWidth(piece + char) > width) {
      pieces.push(piece);
      piece = "";
    }
    piece += char;
  }
  pieces.push(piece);
  return pieces;
}

/** Shortest row text, in letters and digits, that may move a row to a later source line. */
const MIN_MATCH_LENGTH = 3;

/** Keeps only letters and digits, one space apart, so `| **Retry** |` and `│ Retry │` both read `retry`. */
function normalizeForMatch(text: string): string {
  return text
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim()
    .toLowerCase();
}

/**
 * Returns the one-based source line of each rendered markdown row, so a
 * line comment names a line of the file. Rendering keeps the source's
 * order, so each row maps to the first line at or after the previous
 * row's line whose text holds the row's letters and digits. A row that
 * matches no line, such as a blank row or a table border, keeps the
 * previous row's line.
 *
 * @example
 * mapRowsToSourceLines(["Design", "", "Line three"], ["# Design", "", "Line three"]) // [1, 1, 3]
 */
export function mapRowsToSourceLines(rows: string[], source: string[]): number[] {
  const lines = source.map(normalizeForMatch);
  let at = 0;
  return rows.map((row) => {
    const probe = normalizeForMatch(row);
    if (probe.length >= MIN_MATCH_LENGTH) {
      const found = lines.findIndex((line, index) => index >= at && line.includes(probe));
      if (found !== -1) at = found;
    }
    return Math.min(at, Math.max(0, source.length - 1)) + 1;
  });
}

/**
 * Turns a note's YAML front matter into a fenced code block, so the
 * markdown renderer does not read its closing `---` as a heading line.
 * The line count stays the same.
 */
export function fenceFrontMatter(lines: string[]): string[] {
  if (lines[0]?.trim() !== "---") return lines;
  const end = lines.findIndex((line, at) => at > 0 && line.trim() === "---");
  if (end === -1) return lines;
  return lines.map((line, at) => (at === 0 ? "```yaml" : at === end ? "```" : line));
}

/** Where a comment points, at one source line or at the whole file. */
export type CommentScope = { kind: "line"; line: number } | { kind: "file" };

/** A comment, with the artifact's file name and the session whose row the user picked. */
export interface CommentTarget {
  session: string;
  fileName: string;
  scope: CommentScope;
  text: string;
}

/** The first line of every comment message, which tells the agent that the user wrote it in regent. */
export const COMMENT_FIRST_LINE = "Regent: the user commented on your artifact.";

/**
 * Builds the text that `hub send` delivers, or returns null for a blank
 * comment. It holds no artifact text and no folder, only the file name.
 */
export function buildCommentMessage(target: CommentTarget): string | null {
  const text = target.text.trim();
  if (text === "") return null;
  const scope = target.scope.kind === "line" ? `line ${target.scope.line}` : "whole file";
  return [
    COMMENT_FIRST_LINE,
    `Artifact: ${target.fileName}`,
    `Scope: ${scope}`,
    `Comment: ${text}`,
    "Answer in your next report.",
  ].join("\n");
}

/** What the user decided about an artifact with `y` or `n`. */
export type Decision = "approved" | "rejected";

/** A decision, with the artifact's file name and the session whose row the user picked. */
export interface DecisionTarget {
  session: string;
  fileName: string;
  decision: Decision;
}

/** Builds the text that `hub send` delivers for an approval or a rejection. */
export function buildDecisionMessage(target: DecisionTarget): string {
  return [
    `Regent: the user ${target.decision} your artifact.`,
    `Artifact: ${target.fileName}`,
    `Decision: ${target.decision}`,
    "Answer in your next report.",
  ].join("\n");
}

/** Returns the notice the screen shows for a send, the hub's line in green after `sent` and red otherwise. */
export function makeSendNotice(result: SendResult): Notice {
  return { text: result.line, tone: result.outcome === "sent" ? "done" : "problem" };
}

/** The outcome of `hub send`, and the line the hub printed, which the screen shows. */
export interface SendResult {
  outcome: "sent" | "not-sent" | "unsure";
  line: string;
}

/**
 * Maps a `hub send` exit to one outcome. Exit 1 has three meanings, told
 * apart by stderr, `not sent NAME:` (nothing arrived), `unsure NAME:`
 * (it may have arrived) and `sent NAME, but` or `held NAME, but` (it
 * arrived, then a later step failed). A timeout and any other failure
 * are `unsure`, since only `not-sent` may offer a one-key retry.
 */
export function readSendResult(exitCode: number, stdout: string, stderr: string, timedOut: boolean): SendResult {
  const lines = stderr
    .split("\n")
    .map((line) => line.trim().replace(/^hub: /, ""))
    .filter(Boolean);
  if (timedOut) return { outcome: "unsure", line: "hub send timed out" };
  if (exitCode === 0) return { outcome: "sent", line: findFirstLine(stdout) ?? "sent" };
  for (const line of lines) {
    if (line.startsWith("not sent ")) return { outcome: "not-sent", line };
    if (line.startsWith("unsure ")) return { outcome: "unsure", line };
    const arrivedFirst = /^(sent|held) \S+, but /.test(line);
    if (arrivedFirst) return { outcome: "sent", line };
  }
  return { outcome: "unsure", line: lines[0] ?? `hub send ended with exit ${exitCode}` };
}

/** Returns the first line of `text` that is not blank, or null. */
function findFirstLine(text: string): string | null {
  return (
    text
      .split("\n")
      .map((line) => line.trim())
      .find(Boolean) ?? null
  );
}

/** A reader position, as a one-based source line and the wrapped row within that line, counted from zero. */
export interface Position {
  line: number;
  row: number;
}

/** The comment box over the reader. */
export interface CommentBox {
  scope: CommentScope;
  text: string;
  /** False while the comment is being sent, and after a send failure until `e` is pressed. */
  editable: boolean;
  sending: boolean;
  /** Set after a `not-sent` or `unsure` result, with the hub's line. */
  sendFailure: SendResult | null;
}

/** An open artifact, with its lines, the cursor and an open comment box. */
export interface OpenArtifact {
  session: string;
  /** The list row's artifact, which `y` and `n` decide on every page of a doc. */
  artifact: Artifact;
  /** The page on screen, 0 for `artifact` and 1 or more for one of its parts. */
  page: number;
  /** The file name of the page on screen, which a comment names. */
  fileName: string;
  /** The lines of the page on screen. */
  lines: string[];
  cursor: Position;
  comment: CommentBox | null;
  notice: Notice | null;
}

/** Returns an artifact's pages, itself and then its parts, as the reader turns them with `p`. */
export function listDocPages(artifact: Artifact): Artifact[] {
  return [artifact, ...(artifact.parts ?? [])];
}

/** The one screen the viewer shows. The reader keeps the list it came from, so Escape returns to it. */
export type Screen =
  | { kind: "list"; list: ListState }
  | { kind: "reader"; list: ListState; doc: OpenArtifact }
  | { kind: "failure"; step: FailureStep; message: string };

/** What a key asks the extension to do. */
export type Effect =
  | { kind: "none" }
  | { kind: "close" }
  | { kind: "reload" }
  | { kind: "load"; session: string; artifact: Artifact }
  | { kind: "send"; target: CommentTarget }
  | { kind: "decide"; session: string; artifact: Artifact; target: DecisionTarget }
  | { kind: "edit"; artifact: Artifact }
  | { kind: "turn"; page: number; artifact: Artifact };

/** The next screen after a key, and the effect the key asks for. */
export interface KeyResult {
  screen: Screen;
  effect: Effect;
}

const NONE: Effect = { kind: "none" };

/** Applies one key to the current screen and returns the next screen and its effect. */
export function pressScreenKey(screen: Screen, key: DocKey, viewport: Viewport): KeyResult {
  if (screen.kind === "failure") return pressFailureKey(screen, key);
  if (screen.kind === "list") return pressListKey(screen.list, key, viewport);
  if (screen.doc.comment !== null) return pressCommentKey(screen, screen.doc.comment, key);
  return pressReaderKey(screen, key, viewport);
}

/** Returns which letter a key typed, or null for a special key or several letters. */
function readTypedLetter(key: DocKey): string | null {
  return key.name === "text" && key.text.length === 1 ? key.text : null;
}

/** Keys on the screen that names a failed list read. */
function pressFailureKey(screen: Screen, key: DocKey): KeyResult {
  if (key.name === "escape") return { screen, effect: { kind: "close" } };
  if (readTypedLetter(key) === "r") return { screen, effect: { kind: "reload" } };
  return { screen, effect: NONE };
}

/** The decision each letter makes, in the list and in the reader. */
const DECISION_LETTERS: Record<string, Decision> = { y: "approved", n: "rejected" };

/** The direction each key that moves one artifact goes in the list. */
const STEP_DIRECTIONS: Record<string, 1 | -1> = { j: 1, k: -1, down: 1, up: -1 };

/** The direction each page key goes in the list. */
const PAGE_DIRECTIONS: Record<string, 1 | -1> = { " ": 1, b: -1, pageDown: 1, pageUp: -1 };

/**
 * Keys on the list, which move, page, open, approve, reject, edit, retry
 * or reload, and close. A wheel event moves one artifact, as Pi's own
 * lists do, and a page moves `viewport.rows - 1` rows.
 */
function pressListKey(shown: ListState, key: DocKey, viewport: Viewport): KeyResult {
  const list = { ...shown, notice: null };
  const letter = readTypedLetter(key);
  const stay = (next: ListState, effect: Effect = NONE): KeyResult => ({ screen: { kind: "list", list: next }, effect });
  if (key.name === "escape") return stay(list, { kind: "close" });
  const stepDirection = readStepDirection(key, letter);
  if (stepDirection !== undefined) return stay(selectListRow(list, stepArtifactRow(list, stepDirection)));
  const pageDirection = PAGE_DIRECTIONS[letter ?? key.name];
  const page = Math.max(1, viewport.rows - 1);
  if (pageDirection !== undefined) return stay(selectListRow(list, pageArtifactRow(list, pageDirection, page)));
  if (letter === "r") {
    const failed = list.readError;
    if (failed === null) return stay(list, { kind: "reload" });
    return stay(list, { kind: "load", session: failed.session, artifact: failed.artifact });
  }
  const row = list.rows[list.selected];
  const isFileRow = row?.kind === "artifact" && row.artifact.source.kind === "file";
  if (!isFileRow) return stay(list);
  if (key.name === "enter") return stay({ ...list, readError: null }, { kind: "load", session: row.session, artifact: row.artifact });
  if (key.name === "editor") return stay(list, { kind: "edit", artifact: row.artifact });
  const decision = DECISION_LETTERS[letter ?? ""];
  if (decision !== undefined) return stay(list, makeDecideEffect(row.session, row.artifact, decision));
  return stay(list);
}

/** Asks to send a decision on a file artifact to the session whose row the user picked. */
function makeDecideEffect(session: string, artifact: Artifact, decision: Decision): Effect {
  const fileName = artifact.source.kind === "file" ? basename(artifact.source.path) : artifact.label;
  return { kind: "decide", session, artifact, target: { session, fileName, decision } };
}

/** Selects the row at `selected`. Only a real change counts as the user's move, so a key at either end keeps the newest row selected. */
function selectListRow(list: ListState, selected: number): ListState {
  const hasMoved = selected !== list.selected;
  return { ...list, selected, moved: list.moved || hasMoved };
}

/** Returns the way a key moves one artifact in the list, or undefined for a key that does not. */
function readStepDirection(key: DocKey, letter: string | null): 1 | -1 | undefined {
  if (key.name !== "wheel") return STEP_DIRECTIONS[letter ?? key.name];
  if (key.rows === 0) return undefined;
  return key.rows < 0 ? -1 : 1;
}

/** Returns the index of the next artifact row in `direction`, or the current one at either end. */
function stepArtifactRow(list: ListState, direction: 1 | -1): number {
  for (let at = list.selected + direction; at >= 0 && at < list.rows.length; at += direction) {
    if (list.rows[at].kind === "artifact") return at;
  }
  return list.selected;
}

/**
 * Returns the index of the artifact row `page` rows away in `direction`.
 * A session heading there gives the nearest artifact past it, or the one
 * before it at the end of the list.
 */
function pageArtifactRow(list: ListState, direction: 1 | -1, page: number): number {
  const target = Math.min(Math.max(0, list.selected + direction * page), list.rows.length - 1);
  for (const way of [direction, -direction]) {
    for (let at = target; at >= 0 && at < list.rows.length; at += way) {
      if (list.rows[at].kind === "artifact") return at;
    }
  }
  return list.selected;
}

/** Opens the reader on an artifact's lines, with the cursor on line 1. */
export function openReader(list: ListState, session: string, artifact: Artifact, fileName: string, lines: string[]): Screen {
  const doc: OpenArtifact = {
    session,
    artifact,
    page: 0,
    fileName,
    lines,
    cursor: { line: 1, row: 0 },
    comment: null,
    notice: null,
  };
  return { kind: "reader", list, doc };
}

/** Shows another page of the open doc, read after a `turn` effect, with the cursor on line 1. */
export function showReaderPage(doc: OpenArtifact, page: number, fileName: string, lines: string[]): OpenArtifact {
  return { ...doc, page, fileName, lines, cursor: { line: 1, row: 0 }, comment: null, notice: null };
}

/** The way each letter turns a doc's pages in the reader. */
const TURN_DIRECTIONS: Record<string, 1 | -1> = { p: 1, P: -1 };

/**
 * Keys in the reader, which scroll, turn a doc's pages, start a comment,
 * approve, reject, edit, and go back to the list. A wheel event moves
 * the cursor by its rows, and the screen scrolls the text by as many.
 */
function pressReaderKey(screen: Screen & { kind: "reader" }, key: DocKey, viewport: Viewport): KeyResult {
  const letter = readTypedLetter(key);
  const doc = { ...screen.doc, notice: null };
  const stay = (next: OpenArtifact, effect: Effect = NONE): KeyResult => ({ screen: { ...screen, doc: next }, effect });
  const pages = listDocPages(doc.artifact);
  if (key.name === "escape") return { screen: { kind: "list", list: screen.list }, effect: NONE };
  if (key.name === "editor") return stay(doc, { kind: "edit", artifact: pages[doc.page] ?? doc.artifact });
  const decision = DECISION_LETTERS[letter ?? ""];
  if (decision !== undefined) return stay(doc, makeDecideEffect(doc.session, doc.artifact, decision));
  const turn = TURN_DIRECTIONS[letter ?? ""];
  if (turn !== undefined) {
    if (pages.length < 2) return stay(doc);
    // The last page turns to the first, and the first back to the last.
    const nextPage = (doc.page + turn + pages.length) % pages.length;
    return stay(doc, { kind: "turn", page: nextPage, artifact: pages[nextPage] });
  }
  const rows = viewport.layOut(doc.lines);
  const page = Math.max(1, viewport.rows - 1);
  const steps: Record<string, number> = { j: 1, k: -1, " ": page, b: -page, down: 1, up: -1, pageDown: page, pageUp: -page };
  const step = key.name === "wheel" ? key.rows : steps[letter ?? key.name];
  if (step !== undefined) {
    const at = findRowIndex(rows, doc.cursor) + step;
    return stay({ ...doc, cursor: findPosition(rows, Math.min(Math.max(0, at), rows.length - 1)) });
  }
  if (letter === "c") return stay({ ...doc, comment: makeCommentBox({ kind: "line", line: doc.cursor.line }) });
  if (letter === "f") return stay({ ...doc, comment: makeCommentBox({ kind: "file" }) });
  return stay(doc);
}

/** Makes an empty, editable comment box. */
function makeCommentBox(scope: CommentScope): CommentBox {
  return { scope, text: "", editable: true, sending: false, sendFailure: null };
}

/**
 * Keys in the comment box. While it is editable, every printable key
 * types and Enter sends, or adds a new line after a `\`. After a send
 * failure the draft is read-only. `r` resends it only after `not-sent`,
 * and `e` makes it editable again.
 */
function pressCommentKey(screen: Screen & { kind: "reader" }, box: CommentBox, key: DocKey): KeyResult {
  const letter = readTypedLetter(key);
  const withBox = (next: CommentBox | null, effect: Effect = NONE): KeyResult => ({
    screen: { ...screen, doc: { ...screen.doc, comment: next } },
    effect,
  });
  if (box.sending) return withBox(box);
  if (key.name === "escape") return withBox(null);
  if (!box.editable) {
    const canRetry = letter === "r" && box.sendFailure?.outcome === "not-sent";
    if (canRetry) return sendBox(screen, box);
    if (letter === "e") return withBox({ ...box, editable: true, sendFailure: null });
    return withBox(box);
  }
  if (key.name === "backspace") return withBox({ ...box, text: box.text.slice(0, -1) });
  if (key.name === "text") return withBox({ ...box, text: box.text + key.text });
  if (key.name !== "enter") return withBox(box);
  if (box.text.endsWith("\\")) return withBox({ ...box, text: `${box.text.slice(0, -1)}\n` });
  return sendBox(screen, box);
}

/** Asks to send the box's comment, or does nothing for a blank one. */
function sendBox(screen: Screen & { kind: "reader" }, box: CommentBox): KeyResult {
  const target: CommentTarget = {
    session: screen.doc.session,
    fileName: screen.doc.fileName,
    scope: box.scope,
    text: box.text,
  };
  if (buildCommentMessage(target) === null) return { screen, effect: NONE };
  const sending: CommentBox = { ...box, editable: false, sending: true, sendFailure: null };
  return { screen: { ...screen, doc: { ...screen.doc, comment: sending } }, effect: { kind: "send", target } };
}

/** Closes the box with a notice after `sent`. Keeps the draft, read-only, with the hub's line after a failure. */
export function applySendResult(doc: OpenArtifact, result: SendResult): OpenArtifact {
  if (doc.comment === null) return doc;
  if (result.outcome === "sent") return { ...doc, comment: null, notice: makeSendNotice(result) };
  return { ...doc, comment: { ...doc.comment, sending: false, editable: false, sendFailure: result } };
}

/**
 * Returns the index in `rows` of a position, or the nearest row when the
 * line has fewer rows now. A line with no rows, such as one the editor
 * removed, gives the first row of a later line, or the last row.
 */
export function findRowIndex(rows: WrappedRow[], position: Position): number {
  const first = rows.findIndex((row) => row.sourceLine === position.line);
  if (first < 0) {
    const later = rows.findIndex((row) => row.sourceLine > position.line);
    return later < 0 ? Math.max(0, rows.length - 1) : later;
  }
  let last = first;
  while (rows[last + 1]?.sourceLine === position.line) last += 1;
  return Math.min(first + position.row, last);
}

/** Returns the position of the row at `index`. */
function findPosition(rows: WrappedRow[], index: number): Position {
  const line = rows[index]?.sourceLine ?? 1;
  const first = rows.findIndex((row) => row.sourceLine === line);
  return { line, row: index - first };
}

/**
 * Returns the first row to show so that rows `first` to `last` stay in
 * a window of `height` rows that started at `top`. The window moves only
 * when the rows would leave it.
 */
export function keepInView(top: number, first: number, last: number, height: number): number {
  if (first < top) return first;
  if (last >= top + height) return Math.max(0, last - height + 1);
  return top;
}
