/**
 * Pure state for `/artifacts`, with the artifact types, the list rows, word
 * wrapping, the key rules, session decision tracking, the comment and
 * decision messages and `hub send` results. It imports nothing from Pi, so
 * `node --test` loads it directly. Start with `pressScreenKey`,
 * `applyDecisionResult` and `createArtifactSession`.
 */
import { basename, extname } from "node:path";

/** Any short kind label an agent gave `hub artifacts add`, such as `plan`, `diff`, `pr`, `card` or `doc`. */
export type ArtifactKind = string;

/** Whether an artifact came from a hub session or a worker session. */
export type ArtifactOwner = "hub" | "worker";

/** How the reader draws an artifact's lines. */
export type RenderMode = "diff" | "plain" | "markdown";

/** One artifact from `hub artifacts`, either a readable file or a missing row. */
export interface Artifact {
  /** Hub-assigned ID, such as `a3`. */
  id: string;
  kind: ArtifactKind;
  /** The display title shown in the list and reader. */
  label: string;
  /**
   * Where the file is, or why the row cannot be opened. `stored` is true
   * when `hub` saved piped stdin into its own bodies folder. `modified`
   * is `modified_ms` from `hub artifacts --json`, left out when the hub
   * could not read the file.
   */
  source: { kind: "file"; path: string; stored: boolean; modified?: number } | { kind: "missing"; reason: string };
  /**
   * Linked sibling part pages, such as `Guide - UI.md`, in the order
   * the main page links them. They have no row of their own and do not
   * count; the reader shows them after the main page. For a doc's row,
   * `modified` is the newest change of any of its pages.
   */
  parts?: Artifact[];
  /** Saved decision from `hub artifacts`, or null while undecided. */
  decision: SavedDecision | null;
  /** True when the artifact still waits on the user's review. */
  waiting: boolean;
}

/** A session (or the hub itself) with the artifacts it added. */
export interface SessionArtifacts {
  /** Display heading, either the session name or `hub` when unowned. */
  name: string;
  /** Owning Herdr agent name, or null when added outside Herdr. */
  session: string | null;
  owner: ArtifactOwner;
  card: string | null;
  artifacts: Artifact[];
}

/** The step that stopped the list, which the failure screen names. */
export type FailureStep = "artifacts" | "list";

/** A read that stopped the list. A failure is never shown as an empty list. */
export interface Failure {
  ok: false;
  step: FailureStep;
  message: string;
}

/** Either every session with its artifacts and the caller's own hub name, or the read that failed. */
export type ArtifactList = { ok: true; ownSession: string | null; sessions: SessionArtifacts[] } | Failure;

/** Markdown kinds that render through Pi's Markdown component even when saved as `.txt`. */
const MARKDOWN_KINDS = new Set(["plan", "doc", "design", "research", "pr", "card"]);

/** Code and structured text extensions that wrap verbatim instead of reflowing as markdown. */
const PLAIN_EXTENSIONS = new Set([
  ".c",
  ".cjs",
  ".conf",
  ".cpp",
  ".css",
  ".go",
  ".h",
  ".hcl",
  ".html",
  ".ini",
  ".java",
  ".js",
  ".json",
  ".jsx",
  ".mjs",
  ".nix",
  ".py",
  ".rs",
  ".sh",
  ".sql",
  ".tf",
  ".toml",
  ".ts",
  ".tsx",
  ".txt",
  ".xml",
  ".yaml",
  ".yml",
]);

/** Picks how the reader draws an artifact, keeping diffs colored and plain text or code verbatim. */
export function pickRenderMode(kind: ArtifactKind, fileName: string): RenderMode {
  const loweredKind = kind.toLowerCase();
  const ending = extname(fileName).toLowerCase();
  const isDiffKind = loweredKind === "diff";
  const isDiffFile = ending === ".diff" || ending === ".patch";
  if (isDiffKind || isDiffFile) return "diff";
  const isMarkdownFile = ending === ".md" || ending === ".markdown";
  const isTextKind = loweredKind === "text" && !isMarkdownFile;
  const isPlainFile = PLAIN_EXTENSIONS.has(ending) && !MARKDOWN_KINDS.has(loweredKind);
  if (isTextKind || isPlainFile) return "plain";
  return "markdown";
}

/** One row of the artifacts list. It is a session heading or an artifact under one. */
export type ListRow =
  | { kind: "session"; name: string; session: string | null; owner: ArtifactOwner; card: string | null }
  | { kind: "artifact"; name: string; session: string | null; owner: ArtifactOwner; artifact: Artifact };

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
    if (isNewRun) rows.push({ kind: "session", name: session.name, session: session.session, owner: session.owner, card: session.card });
    rows.push({ kind: "artifact", name: session.name, session: session.session, owner: session.owner, artifact });
  }
  return rows;
}

/** A saved approval or rejection of one artifact. */
export interface SavedDecision {
  decision: Decision;
  /** When the user decided, in milliseconds since 1970. */
  at: number;
  /** The file's last change when the user decided, or null when `stat` failed. */
  modified: number | null;
}

/**
 * Keeps artifacts that still wait on the user's review, plus any item
 * decided at `cutoff` or later so a row the user decides while the
 * screen is open stays in view until the next list.
 */
export function keepWaitingArtifacts(
  sessions: SessionArtifacts[],
  cutoff = Number.POSITIVE_INFINITY,
): SessionArtifacts[] {
  const isWaiting = (artifact: Artifact): boolean => {
    if (artifact.waiting) return true;
    const saved = artifact.decision;
    if (saved === null) return true;
    return saved.at >= cutoff;
  };
  return sessions.map((session) => ({ ...session, artifacts: session.artifacts.filter(isWaiting) }));
}

/**
 * Updates one artifact's decision in memory right after `hub artifacts
 * decide` succeeds, so the open screen and the yellow count drop at once.
 */
export function applyLocalDecision(
  sessions: SessionArtifacts[],
  artifactId: string,
  saved: SavedDecision,
): SessionArtifacts[] {
  return sessions.map((session) => ({
    ...session,
    artifacts: session.artifacts.map((artifact) =>
      artifact.id === artifactId ? { ...artifact, decision: saved, waiting: false } : artifact,
    ),
  }));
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
  /** True once the user moved the selection. Until then the newest artifact stays selected as reloads arrive. */
  moved: boolean;
  readError: { name: string; session: string | null; owner: ArtifactOwner; artifact: Artifact; message: string } | null;
  notice: Notice | null;
}

/** Reports whether a list row is an artifact still waiting on review. */
function isWaitingRow(row: ListRow): boolean {
  const isArtifact = row.kind === "artifact";
  return isArtifact && row.artifact.waiting;
}

/** Makes the list state with the first waiting artifact selected, or the first artifact when none waits. */
export function makeListState(sessions: SessionArtifacts[]): ListState {
  const rows = flattenSessions(sessions);
  const firstWaiting = rows.findIndex(isWaitingRow);
  const firstArtifact = rows.findIndex((row) => row.kind === "artifact");
  const selected = firstWaiting !== -1 ? firstWaiting : firstArtifact;
  return { rows, selected, moved: false, readError: null, notice: null };
}

/**
 * Puts a newer list in place when a read ends. After the user moved, it
 * keeps the same artifact selected, so a row that arrives above it never
 * moves the user's place. Before that, or when the selected row is gone,
 * it selects the first artifact.
 */
export function refreshListState(list: ListState, sessions: SessionArtifacts[]): ListState {
  const fresh = makeListState(sessions);
  const old = list.rows[list.selected];
  const kept = { readError: list.readError, notice: list.notice, moved: list.moved };
  const isArtifactSelected = old?.kind === "artifact";
  if (!list.moved || !isArtifactSelected) return { ...fresh, ...kept };
  const isSameRow = (row: ListRow): boolean => row.kind === "artifact" && row.artifact.id === old.artifact.id;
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
 * lines at the current width. The screen draws each artifact in its
 * render mode; a test may pass `wrapSourceLines`.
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

/** Wraps one line into rows of at most `width`. */
function wrapOneLine(line: string, width: number): string[] {
  if (line.length <= width) return [line];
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
    const fitsAfterIndent = row.length + word.length <= width;
    const fits = row.length + 1 + word.length <= width;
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

/** Cuts a word into pieces of at most `width` characters, such as a URL wider than the screen. */
function splitWideWord(word: string, width: number): string[] {
  const pieces: string[] = [];
  for (let at = 0; at < word.length; at += width) pieces.push(word.slice(at, at + width));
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

/** A comment, with the artifact identity, owner and session. */
export interface CommentTarget {
  artifactId: string;
  title: string;
  session: string | null;
  owner: ArtifactOwner;
  path: string;
  fileName: string;
  stored: boolean;
  scope: CommentScope;
  text: string;
}

/** The first line of every comment message, which tells the agent that the user wrote it in regent. */
export const COMMENT_FIRST_LINE = "Regent: the user commented on your artifact.";

/**
 * Builds the text that `hub send` delivers, or returns null for a blank
 * comment. Includes `hub artifacts show` for stdin bodies so the agent
 * can read exact line numbers back.
 */
export function buildCommentMessage(target: CommentTarget): string | null {
  const text = target.text.trim();
  if (text === "") return null;
  const scope = target.scope.kind === "line" ? `line ${target.scope.line}` : "whole file";
  const lines = [COMMENT_FIRST_LINE, `Artifact: ${target.artifactId} (${target.title})`, `File: ${target.fileName}`];
  if (target.stored) lines.push(`Read with: hub artifacts show ${target.artifactId}`);
  lines.push(`Scope: ${scope}`, `Comment: ${text}`, "Answer in your next report.");
  return lines.join("\n");
}

/**
 * Builds the text delivered to this hub's Pi chat for a same-hub or
 * unowned artifact, or when another session is gone. Returns null when blank.
 */
export function buildHubCommentMessage(target: CommentTarget, goneSession?: string): string | null {
  const text = target.text.trim();
  if (text === "") return null;
  const scope = target.scope.kind === "line" ? `line ${target.scope.line}` : "whole file";
  const lines = [
    "Regent: the user commented on an artifact in /artifacts.",
    `Artifact: ${target.artifactId} (${target.title})`,
    `File: ${target.path}`,
  ];
  if (goneSession !== undefined) lines.push(`Session: ${goneSession} is gone, so regent sent this to you instead.`);
  lines.push(`Scope: ${scope}`, `Comment: ${text}`);
  return lines.join("\n");
}

/** What the user decided about an artifact with `y` or `n`. */
export type Decision = "approved" | "rejected";

/** A decision, with the artifact identity, owner and session. */
export interface DecisionTarget {
  artifactId: string;
  title: string;
  session: string | null;
  owner: ArtifactOwner;
  path: string;
  fileName: string;
  stored: boolean;
  decision: Decision;
}

/** Builds the text that `hub send` delivers for an approval or a rejection. */
export function buildDecisionMessage(target: DecisionTarget): string {
  return [
    `Regent: the user ${target.decision} your artifact.`,
    `Artifact: ${target.artifactId} (${target.title})`,
    `File: ${target.fileName}`,
    `Decision: ${target.decision}`,
    "Answer in your next report.",
  ].join("\n");
}

/** Builds the text delivered to this hub's Pi chat for an approval or a rejection. */
export function buildHubDecisionMessage(target: DecisionTarget, goneSession?: string): string {
  const lines = [
    `Regent: the user ${target.decision} an artifact in /artifacts.`,
    `Artifact: ${target.artifactId} (${target.title})`,
    `File: ${target.path}`,
  ];
  if (goneSession !== undefined) lines.push(`Session: ${goneSession} is gone, so regent sent this to you instead.`);
  lines.push(`Decision: ${target.decision}`);
  return lines.join("\n");
}

/** Returns the notice the screen shows for a send, the hub's line in green after `sent` and red otherwise. */
function makeSendNotice(result: SendResult): Notice {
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
  /** Display heading of the session, or `hub` when unowned. */
  name: string;
  /** Owning Herdr agent name, or null when unowned. */
  session: string | null;
  owner: ArtifactOwner;
  /** The list row's artifact, which `y` and `n` decide on every page of a doc. */
  artifact: Artifact;
  /** The page on screen, 0 for `artifact` and 1 or more for one of its parts. */
  page: number;
  /** The full path of the page on screen. */
  path: string;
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
  | { kind: "load"; name: string; session: string | null; owner: ArtifactOwner; artifact: Artifact }
  | { kind: "send"; target: CommentTarget }
  | { kind: "decide"; session: string | null; artifact: Artifact; target: DecisionTarget }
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
    return stay(list, { kind: "load", name: failed.name, session: failed.session, owner: failed.owner, artifact: failed.artifact });
  }
  const row = list.rows[list.selected];
  const isArtifactRow = row?.kind === "artifact";
  const isFileRow = isArtifactRow && row.artifact.source.kind === "file";
  if (!isFileRow) return stay(list);
  if (key.name === "enter") return stay({ ...list, readError: null }, { kind: "load", name: row.name, session: row.session, owner: row.owner, artifact: row.artifact });
  if (key.name === "editor") return stay(list, { kind: "edit", artifact: row.artifact });
  const decision = DECISION_LETTERS[letter ?? ""];
  if (decision !== undefined) return stay(list, makeDecideEffect(row.session, row.owner, row.artifact, decision));
  return stay(list);
}

/** Asks to send a decision on a file artifact to the session whose row the user picked. */
function makeDecideEffect(session: string | null, owner: ArtifactOwner, artifact: Artifact, decision: Decision): Effect {
  const path = artifact.source.kind === "file" ? artifact.source.path : artifact.label;
  const fileName = artifact.source.kind === "file" ? basename(artifact.source.path) : artifact.label;
  const stored = artifact.source.kind === "file" ? artifact.source.stored : false;
  return {
    kind: "decide",
    session,
    artifact,
    target: { artifactId: artifact.id, title: artifact.label, session, owner, path, fileName, stored, decision },
  };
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
export function openReader(
  list: ListState,
  name: string,
  session: string | null,
  owner: ArtifactOwner,
  artifact: Artifact,
  path: string,
  lines: string[],
): Screen {
  const doc: OpenArtifact = {
    name,
    session,
    owner,
    artifact,
    page: 0,
    path,
    fileName: basename(path),
    lines,
    cursor: { line: 1, row: 0 },
    comment: null,
    notice: null,
  };
  return { kind: "reader", list, doc };
}

/** Shows another page of the open doc, read after a `turn` effect, with the cursor on line 1. */
export function showReaderPage(doc: OpenArtifact, page: number, path: string, lines: string[]): OpenArtifact {
  return { ...doc, page, path, fileName: basename(path), lines, cursor: { line: 1, row: 0 }, comment: null, notice: null };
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
  if (decision !== undefined) return stay(doc, makeDecideEffect(doc.session, doc.owner, doc.artifact, decision));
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
  const stored = screen.doc.artifact.source.kind === "file" ? screen.doc.artifact.source.stored : false;
  const target: CommentTarget = {
    artifactId: screen.doc.artifact.id,
    title: screen.doc.artifact.label,
    session: screen.doc.session,
    owner: screen.doc.owner,
    path: screen.doc.path,
    fileName: screen.doc.fileName,
    stored,
    scope: box.scope,
    text: box.text,
  };
  if (buildCommentMessage(target) === null) return { screen, effect: NONE };
  const sending: CommentBox = { ...box, editable: false, sending: true, sendFailure: null };
  return { screen: { ...screen, doc: { ...screen.doc, comment: sending } }, effect: { kind: "send", target } };
}

/** Whether a list read opens `/artifacts`, refreshes after a decision, or reloads via `r`. */
export type ListReadMode = "open" | "refresh" | "reload";

/** Whether a `y` or `n` decision both sent and saved, or failed during send or save. */
export type DecisionOutcome =
  | { ok: true; artifactId: string; decision: Decision; title: string }
  | { ok: false; line: string };

/** The next screen after a `y` or `n` decision finishes, and whether the list refreshes at once. */
interface DecisionTransition {
  screen: Screen;
  refresh: boolean;
}

/** One artifact decided while `/artifacts` stays open, kept visible with its mark until close or `r`. */
interface KeptDecision {
  name: string;
  session: string | null;
  owner: ArtifactOwner;
  card: string | null;
  artifact: Artifact;
}

/** Dependencies injected into `createArtifactSession` for list reads, delivery and persistence. */
interface ArtifactSessionDeps {
  readWaiting(): Promise<ArtifactList>;
  sendDecision(target: DecisionTarget): Promise<SendResult>;
  saveDecision(artifact: Artifact, decision: Decision): Promise<{ modified: number | null; failure: string | null }>;
  onSaved(artifactId: string, saved: SavedDecision): void;
  now?: () => number;
}

/** Per-open `/artifacts` state that keeps decided rows visible across post-decision refreshes. */
interface ArtifactSession {
  readList(mode: ListReadMode): Promise<ArtifactList>;
  decide(target: DecisionTarget, artifact: Artifact): Promise<DecisionOutcome>;
  findMark(artifact: Artifact): Decision | undefined;
}

/** Builds the grouping key matching `groupArtifactsBySession` in `artifact-source.ts`. */
function buildSessionKey(group: { owner: ArtifactOwner; session: string | null; card: string | null }): string {
  return `${group.owner}\0${group.session ?? ""}\0${group.card ?? ""}`;
}

/** Returns an artifact's file change time for ordering, or -1 when missing. */
function readModifiedAt(artifact: Artifact): number {
  return artifact.source.kind === "file" ? (artifact.source.modified ?? -1) : -1;
}

/**
 * Inserts `item` into `items` at the place `itemKey` held in `previousOrder`,
 * anchored before the first surviving follower or after the last surviving
 * predecessor. Falls back to `findFallbackIndex` when no neighbor survived.
 */
function insertByPreviousOrder<T>(
  items: T[],
  item: T,
  itemKey: string,
  previousOrder: readonly string[],
  readKey: (value: T) => string,
  findFallbackIndex?: () => number,
): void {
  const prevAt = previousOrder.indexOf(itemKey);
  if (prevAt !== -1) {
    for (let at = prevAt + 1; at < previousOrder.length; at += 1) {
      const found = items.findIndex((existing) => readKey(existing) === previousOrder[at]);
      if (found !== -1) {
        items.splice(found, 0, item);
        return;
      }
    }
    for (let at = prevAt - 1; at >= 0; at -= 1) {
      const found = items.findIndex((existing) => readKey(existing) === previousOrder[at]);
      if (found !== -1) {
        items.splice(found + 1, 0, item);
        return;
      }
    }
  }
  const fallback = findFallbackIndex === undefined ? items.length : findFallbackIndex();
  items.splice(fallback, 0, item);
}

/** Returns the session and artifact index `artifactId` held in `sessions`, or high sentinels when absent. */
function findPreviousPosition(
  sessions: readonly SessionArtifacts[],
  artifactId: string,
): { sessionAt: number; artifactAt: number } {
  for (const [sessionAt, session] of sessions.entries()) {
    const artifactAt = session.artifacts.findIndex((artifact) => artifact.id === artifactId);
    if (artifactAt !== -1) return { sessionAt, artifactAt };
  }
  return { sessionAt: Number.POSITIVE_INFINITY, artifactAt: Number.POSITIVE_INFINITY };
}

/**
 * Merges artifacts decided since `cutoff` back into a refreshed waiting
 * list at the place each row held in `previousSessions`, so decided rows
 * stay visible without jumping to the bottom. A decision recorded at or
 * after `startedAt` replaces any stale waiting copy from an older read.
 */
function mergeKeptDecisions(
  sessions: readonly SessionArtifacts[],
  kept: readonly KeptDecision[],
  cutoff: number,
  startedAt: number,
  previousSessions: readonly SessionArtifacts[],
): SessionArtifacts[] {
  const newerKept = new Map<string, Artifact>();
  for (const entry of kept) {
    const saved = entry.artifact.decision;
    if (saved === null) continue;
    const isAfterCutoff = saved.at >= cutoff;
    const isNewerThanRead = saved.at >= startedAt;
    if (isAfterCutoff && isNewerThanRead) newerKept.set(entry.artifact.id, entry.artifact);
  }
  const merged: SessionArtifacts[] = sessions.map((session) => ({
    ...session,
    artifacts: session.artifacts.map((artifact) => newerKept.get(artifact.id) ?? artifact),
  }));
  const presentIds = new Set(merged.flatMap((session) => session.artifacts.map((artifact) => artifact.id)));
  const orderedKept = [...kept].sort((a, b) => {
    const posA = findPreviousPosition(previousSessions, a.artifact.id);
    const posB = findPreviousPosition(previousSessions, b.artifact.id);
    return posA.sessionAt !== posB.sessionAt ? posA.sessionAt - posB.sessionAt : posA.artifactAt - posB.artifactAt;
  });
  const prevSessionKeys = previousSessions.map(buildSessionKey);
  for (const entry of orderedKept) {
    const saved = entry.artifact.decision;
    if (saved === null) continue;
    const isBeforeCutoff = saved.at < cutoff;
    const alreadyPresent = presentIds.has(entry.artifact.id);
    if (isBeforeCutoff || alreadyPresent) continue;
    const entryKey = buildSessionKey(entry);
    const match = merged.find((session) => buildSessionKey(session) === entryKey);
    const prevGroup = previousSessions.find((session) => buildSessionKey(session) === entryKey);
    if (match !== undefined) {
      const prevIds = prevGroup === undefined ? [] : prevGroup.artifacts.map((artifact) => artifact.id);
      const findByModified = (): number => {
        const entryTime = readModifiedAt(entry.artifact);
        const olderAt = match.artifacts.findIndex((existing) => readModifiedAt(existing) < entryTime);
        return olderAt === -1 ? match.artifacts.length : olderAt;
      };
      insertByPreviousOrder(match.artifacts, entry.artifact, entry.artifact.id, prevIds, (item) => item.id, findByModified);
    } else {
      const group: SessionArtifacts = {
        name: entry.name,
        session: entry.session,
        owner: entry.owner,
        card: entry.card,
        artifacts: [entry.artifact],
      };
      insertByPreviousOrder(merged, group, entryKey, prevSessionKeys, buildSessionKey);
    }
  }
  return merged;
}

/** Finds the session heading metadata that held `artifactId`, or falls back to `target`. */
function findSessionMeta(
  sessions: readonly SessionArtifacts[],
  artifactId: string,
  target: DecisionTarget,
): { name: string; session: string | null; owner: ArtifactOwner; card: string | null } {
  for (const session of sessions) {
    if (session.artifacts.some((artifact) => artifact.id === artifactId)) {
      return { name: session.name, session: session.session, owner: session.owner, card: session.card };
    }
  }
  return { name: target.session ?? "hub", session: target.session, owner: target.owner, card: null };
}

/**
 * Tracks one open `/artifacts` overlay so post-decision refreshes keep
 * the open-time cutoff and keep decided rows marked with check or cross
 * in place until `/artifacts` closes or a manual `r` reload resets the
 * cutoff.
 */
export function createArtifactSession(deps: ArtifactSessionDeps): ArtifactSession {
  const clock = deps.now ?? Date.now;
  let cutoff = clock();
  let readSeq = 0;
  let lastSessions: SessionArtifacts[] = [];
  const kept = new Map<string, KeptDecision>();
  return {
    readList: async (mode: ListReadMode): Promise<ArtifactList> => {
      readSeq += 1;
      const seq = readSeq;
      const startedAt = clock();
      if (mode === "reload") {
        cutoff = startedAt;
        kept.clear();
      }
      const list = await deps.readWaiting();
      if (!list.ok) return list;
      for (const session of list.sessions) {
        for (const artifact of session.artifacts) {
          if (!artifact.waiting) continue;
          const savedAt = kept.get(artifact.id)?.artifact.decision?.at;
          const hasSavedAt = savedAt !== undefined;
          const isOlderDecision = hasSavedAt && savedAt < startedAt;
          if (isOlderDecision) kept.delete(artifact.id);
        }
      }
      const waiting = keepWaitingArtifacts(list.sessions, cutoff);
      const merged = mergeKeptDecisions(waiting, [...kept.values()], cutoff, startedAt, lastSessions);
      if (seq === readSeq) lastSessions = merged;
      return { ...list, sessions: merged };
    },
    decide: async (target: DecisionTarget, artifact: Artifact): Promise<DecisionOutcome> => {
      const result = await deps.sendDecision(target);
      if (result.outcome !== "sent") return { ok: false, line: result.line };
      const { modified, failure } = await deps.saveDecision(artifact, target.decision);
      if (failure !== null) return { ok: false, line: `${result.line}; ${failure}` };
      const saved: SavedDecision = { decision: target.decision, at: clock(), modified };
      const meta = findSessionMeta(lastSessions, artifact.id, target);
      kept.set(artifact.id, { ...meta, artifact: { ...artifact, decision: saved, waiting: false } });
      deps.onSaved(artifact.id, saved);
      return { ok: true, artifactId: artifact.id, decision: target.decision, title: target.title };
    },
    findMark: (artifact: Artifact): Decision | undefined => {
      const local = kept.get(artifact.id)?.artifact.decision ?? null;
      if (local !== null) return local.decision;
      if (artifact.waiting) return undefined;
      if (artifact.decision === null) return undefined;
      return artifact.decision.at >= cutoff ? artifact.decision.decision : undefined;
    },
  };
}

/**
 * Updates `list` after a decision succeeds, marking `artifactId` no
 * longer waiting and moving selection to the nearest waiting row.
 */
function finishListDecision(list: ListState, artifactId: string, notice: Notice): ListState {
  const rows = list.rows.map((row) => {
    const isDecided = row.kind === "artifact" && row.artifact.id === artifactId;
    return isDecided ? { ...row, artifact: { ...row.artifact, waiting: false } } : row;
  });
  const decidedAt = rows.findIndex((row) => row.kind === "artifact" && row.artifact.id === artifactId);
  const start = decidedAt === -1 ? list.selected : decidedAt;
  const nextWaiting = findNextWaitingRow(rows, start);
  if (nextWaiting !== -1) return { ...list, rows, selected: nextWaiting, notice };
  return { ...list, rows, moved: false, notice };
}

/** Finds the nearest waiting artifact row after `start`, or before `start` when none follows. */
function findNextWaitingRow(rows: readonly ListRow[], start: number): number {
  for (let at = start + 1; at < rows.length; at += 1) {
    if (isWaitingRow(rows[at])) return at;
  }
  for (let at = start - 1; at >= 0; at -= 1) {
    if (isWaitingRow(rows[at])) return at;
  }
  return -1;
}

/**
 * Updates the screen after a `y` or `n` decision finishes. When both
 * send and save succeeded, returns to the list with an `Approved: ...`
 * or `Rejected: ...` notice, moves selection to a waiting row, and asks
 * for an immediate refresh; when either failed, stays on the current
 * screen with the error so the user can press `y` or `n` again.
 */
export function applyDecisionResult(screen: Screen, outcome: DecisionOutcome): DecisionTransition {
  if (outcome.ok) {
    const verb = outcome.decision === "approved" ? "Approved" : "Rejected";
    const notice: Notice = { text: `${verb}: ${outcome.title}`, tone: "done" };
    if (screen.kind === "reader") {
      return { screen: { kind: "list", list: finishListDecision(screen.list, outcome.artifactId, notice) }, refresh: true };
    }
    if (screen.kind === "list") {
      return { screen: { kind: "list", list: finishListDecision(screen.list, outcome.artifactId, notice) }, refresh: true };
    }
    return { screen: { kind: "list", list: { ...makeListState([]), notice } }, refresh: true };
  }
  const notice: Notice = { text: outcome.line, tone: "problem" };
  if (screen.kind === "reader") {
    return { screen: { ...screen, doc: { ...screen.doc, notice } }, refresh: false };
  }
  if (screen.kind === "list") {
    return { screen: { kind: "list", list: { ...screen.list, notice } }, refresh: false };
  }
  return { screen, refresh: false };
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
