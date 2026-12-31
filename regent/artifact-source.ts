/**
 * Reads the hub records that name each session's artifacts, and the
 * artifacts themselves. `readRunSessions` gives each session's card and
 * the design docs and research notes its reports name, and `card show`
 * gives the plans, design docs and research notes the card links or
 * names. Each file lists once, under the session with the newest report.
 * A design doc's part pages, such as `DESIGN-Retry - UI`, have no row of
 * their own and ride on its main page's row. It never walks the working
 * tree. Start with `makeArtifactReader` and `readArtifact`.
 */
import { readdir, readFile, realpath, stat } from "node:fs/promises";
import { basename, dirname, isAbsolute, join, relative, sep } from "node:path";
import { type HubPlaces, readRunSessions, type SessionCard } from "./artifact-sessions.ts";
import type { Exec, ExecResult } from "./board.ts";
import {
  type Artifact,
  type ArtifactKind,
  type ArtifactList,
  makeNoteLabel,
  orderDocParts,
  parseDocNames,
  readNoteKind,
  readPlanName,
  type SessionArtifacts,
} from "./artifacts.ts";

/**
 * `card show` and `nobs find` each run this many at once. On the hub's
 * PC, sixteen `card show` calls took as long as one. `nobs find` asks
 * one broker that answers about one find at a time, so more at once only
 * makes each wait longer, up to its timeout.
 */
const CARD_READS_AT_ONCE = 16;
const NOTE_FINDS_AT_ONCE = 8;
const CARD_TIMEOUT_MS = 15_000;
const NOBS_TIMEOUT_MS = 10_000;
/** The order of kinds under each session. */
const KIND_ORDER: ArtifactKind[] = ["plan", "design", "research"];
/** A larger file is refused, since the reader holds every line in memory. */
const MAX_ARTIFACT_BYTES = 2_000_000;

/**
 * Returns the vault folder from `nobs vault path` after `realpath`, the
 * only folder an artifact read may stay inside. A failed `nobs` gives
 * null, so every row still lists but none opens.
 */
export async function findVaultFolder(exec: Exec): Promise<string | null> {
  const vault = await exec("nobs", ["vault", "path"], { timeout: NOBS_TIMEOUT_MS });
  const vaultPath = vault.code === 0 && !vault.killed ? vault.stdout.trim() : "";
  if (vaultPath === "") return null;
  return realpath(vaultPath).catch(() => vaultPath);
}

/** A list read so far, and how many sessions it still reads. The screen draws each one as it comes. */
export interface ListProgress {
  list: ArtifactList;
  sessionsLeft: number;
}

/** Lists the sessions' artifacts, and keeps each card's rows for the next list. */
export interface ArtifactReader {
  /**
   * Lists every session with the artifacts its card or reports link or
   * name. It calls `show` once the sessions are known, then after each
   * session's notes are found, and resolves with the whole list. `fresh`
   * forgets the kept cards and notes first, so the list reads the vault
   * again.
   */
  readList(run: string, show: (progress: ListProgress) => void, fresh: boolean): Promise<ArtifactList>;
}

/**
 * Makes a reader that keeps each card's rows and each note it looked for
 * as long as the extension runs. Many sessions share a card, so rows are
 * kept by card key. A card or note whose read timed out or failed is
 * read again the next time, since that may not repeat.
 */
export function makeArtifactReader(exec: Exec, places: HubPlaces): ArtifactReader {
  const cards = new Map<string, Promise<Artifact[]>>();
  const notes = new Map<string, Promise<Artifact>>();
  const folders = new Set<string>();
  const cardSlot = makeSlots(CARD_READS_AT_ONCE);
  const noteSlot = makeSlots(NOTE_FINDS_AT_ONCE);
  // A note in a folder that held an earlier note needs no `nobs find`. The folders grow while a find waits for its slot.
  const findNoteNearOthers = async (name: string): Promise<Artifact> =>
    (await findInFolders(name, folders)) ?? noteSlot(async () => (await findInFolders(name, folders)) ?? findNote(name, exec, folders));
  const reads: NoteReads = {
    showCard: (key) => cardSlot(() => exec("card", ["show", key, "--json"], { timeout: CARD_TIMEOUT_MS })),
    readNote: (name) => keepRead(notes, name, async () => addDocParts(await findMainPage(await findNoteNearOthers(name))), (note) => !isRetryRow(note)),
  };
  const readCard = (key: string): Promise<Artifact[]> => keepRead(cards, key, () => readCardArtifacts(key, reads), (rows) => !rows.some(isRetryRow));
  return {
    async readList(run, show, fresh) {
      if (fresh) {
        cards.clear();
        notes.clear();
      }
      try {
        return await streamSessionArtifacts(run, exec, places, { readCard, readNote: reads.readNote }, show);
      } catch (error) {
        // `exec` turns a failed command into a result, so a throw here is a bug or a broken file system.
        const list: ArtifactList = { ok: false, step: "list", message: String(error) };
        show({ list, sessionsLeft: 0 });
        return list;
      }
    },
  };
}

/** The kept reads one list uses. Each gives a card's rows or a note's row, with its part pages, as `addDocParts` adds them. */
interface KeptReads {
  readCard(key: string): Promise<Artifact[]>;
  readNote(name: string): Promise<Artifact>;
}

/** Does the work of `readList`, which catches what it throws. A failed session list fails the whole list. */
async function streamSessionArtifacts(
  run: string,
  exec: Exec,
  places: HubPlaces,
  reads: KeptReads,
  show: (progress: ListProgress) => void,
): Promise<ArtifactList> {
  const sessions = await readRunSessions(run, exec, places);
  if (!Array.isArray(sessions)) {
    show({ list: sessions, sessionsLeft: 0 });
    return sessions;
  }
  const rows = new Map<SessionCard, Artifact[]>();
  // A stable sort, so sessions with no report keep the running ones first.
  const newestFirst = [...sessions].sort((a, b) => b.reportedAt - a.reportedAt);
  const makeList = (): ArtifactList => {
    const isFirstRow = makeRepeatFilter();
    return {
      ok: true,
      sessions: newestFirst.map((session): SessionArtifacts => ({
        name: session.name,
        card: session.card,
        artifacts: (rows.get(session) ?? []).filter(isFirstRow),
      })),
    };
  };
  const toRead = sessions.filter((session) => {
    const hasCard = session.card !== null;
    const hasNotes = session.notes.length > 0;
    // A card whose artifacts wait on no review keeps its session unread, so it lists nothing.
    return session.waitsOnUser && (hasCard || hasNotes);
  });
  show({ list: makeList(), sessionsLeft: toRead.length });
  await Promise.all(
    toRead.map(async (session) => {
      rows.set(session, await readSessionRows(session, reads));
      show({ list: makeList(), sessionsLeft: toRead.length - rows.size });
    }),
  );
  return makeList();
}

/**
 * Returns a session's rows, the notes its card links or names, then the
 * notes its reports name, each kind together in that order. A note that
 * the card and a report both name gives two rows here, and the list
 * keeps the first.
 */
async function readSessionRows(session: SessionCard, reads: KeptReads): Promise<Artifact[]> {
  const card = session.card;
  const [cardRows, reportRows] = await Promise.all([
    card === null ? [] : reads.readCard(card).catch((error: unknown) => [makeUnreadCard(card, String(error))]),
    Promise.all(session.notes.map((name) => reads.readNote(name))),
  ]);
  // Report text is prose, so a name `nobs` cannot find is often not a note, such as a phrase that ends in `.md`.
  const found = reportRows.filter((row) => !isNotFound(row));
  // A stable sort, so each kind keeps the card's order, then the reports' order.
  const rows = [...cardRows, ...found].sort((a, b) => KIND_ORDER.indexOf(a.kind) - KIND_ORDER.indexOf(b.kind));
  return Promise.all(rows.map(addModifiedTime));
}

/**
 * Returns a file row with its newest change time, read now, since the
 * kept rows of a card may be older than the files. A row whose files
 * `stat` cannot read keeps no time.
 */
async function addModifiedTime(artifact: Artifact): Promise<Artifact> {
  if (artifact.source.kind !== "file") return artifact;
  const modified = await findNewestChange(artifact);
  return modified === null ? artifact : { ...artifact, source: { ...artifact.source, modified } };
}

/**
 * Returns the last change of a row's file or of any of its part pages,
 * in milliseconds since 1970, so a doc whose agent revised only a part
 * page counts as changed. Returns null when `stat` reads none of them.
 */
export async function findNewestChange(artifact: Artifact): Promise<number | null> {
  const paths = [artifact, ...(artifact.parts ?? [])].flatMap((page) => (page.source.kind === "file" ? [page.source.path] : []));
  const times = await Promise.all(paths.map((path) => stat(path).then((info) => info.mtimeMs, () => null)));
  const read = times.filter((time) => time !== null);
  return read.length === 0 ? null : Math.max(...read);
}

/** Reports whether a row stands for a name `nobs find` found no note for. */
function isNotFound(artifact: Artifact): boolean {
  return artifact.source.kind === "missing" && artifact.source.reason === "not found";
}

/** The missing-row reasons that a later read may not repeat. */
const RETRY_REASONS = new Set(["card show timed out", "nobs timed out", "nobs failed"]);

/** Reports whether a row is missing for a reason a later read may not repeat, such as a timeout. */
function isRetryRow(artifact: Artifact): boolean {
  return artifact.source.kind === "missing" && RETRY_REASONS.has(artifact.source.reason);
}

/** The calls one card read makes. `readNote` gives a note's row with its part pages. */
interface NoteReads {
  showCard(key: string): Promise<ExecResult>;
  readNote(name: string): Promise<Artifact>;
}

/** The one missing row that stands for a card that could not be read. */
function makeUnreadCard(key: string, reason: string): Artifact {
  return { kind: "plan", label: `card ${key}`, source: { kind: "missing", reason } };
}

/**
 * Reads one card's plan links, then the design docs and research notes
 * its text links or its Log names, each found with `nobs find` and
 * given its part pages. A card that cannot be read gives one missing
 * row, so one broken card does not hide every other session.
 */
async function readCardArtifacts(key: string, reads: NoteReads): Promise<Artifact[]> {
  const unreadCard = (reason: string): Artifact[] => [makeUnreadCard(key, reason)];
  const result = await reads.showCard(key);
  if (result.killed) return unreadCard("card show timed out");
  if (result.code !== 0) return unreadCard(describeExecError(result.stderr, "card show"));
  const card = parseJson(result.stdout);
  if (!isRecord(card)) return unreadCard("card show printed no JSON");
  const links = Array.isArray(card["plans"]) ? card["plans"].filter((link) => typeof link === "string") : [];
  const sections = isRecord(card["sections"]) ? card["sections"] : {};
  const texts = Object.fromEntries(Object.entries(sections).filter((entry): entry is [string, string] => typeof entry[1] === "string"));
  const names = [...new Set([...links.map(readPlanName), ...parseDocNames(texts)])];
  return Promise.all(names.map((name) => reads.readNote(name)));
}

/**
 * Returns the note `<folder>/<name>.md` in the first folder that has it,
 * or null. A name with a folder in it is left to `nobs find`. A note
 * found here is not checked for a second note of the same name, which
 * `nobs find` would call ambiguous.
 */
async function findInFolders(name: string, folders: Set<string>): Promise<Artifact | null> {
  if (name.includes("/") || folders.size === 0) return null;
  const paths = [...folders].map((folder) => join(folder, `${name}.md`));
  const isFile = await Promise.all(paths.map((path) => stat(path).then((info) => info.isFile(), () => false)));
  const path = paths.find((_, at) => isFile[at]);
  return path === undefined ? null : { kind: readNoteKind(name), label: makeNoteLabel(name), source: { kind: "file", path } };
}

/**
 * Finds a note with `nobs find`, which exits 0 for `found`, `not_found`
 * and `ambiguous` alike, and adds a found note's folder to `folders`. A
 * note it cannot find is a missing row, so the rest of the list still
 * opens.
 */
async function findNote(name: string, exec: Exec, folders: Set<string>): Promise<Artifact> {
  const kind = readNoteKind(name);
  const label = makeNoteLabel(name);
  const missing = (reason: string): Artifact => ({ kind, label, source: { kind: "missing", reason } });
  const result = await exec("nobs", ["find", name], { timeout: NOBS_TIMEOUT_MS });
  if (result.killed) return missing("nobs timed out");
  if (result.code !== 0) return missing("nobs failed");
  const found = parseJson(result.stdout);
  const state = isRecord(found) ? found["status"] : undefined;
  const path = isRecord(found) ? found["path"] : undefined;
  const isFound = state === "found" && typeof path === "string";
  if (isFound) {
    folders.add(dirname(path));
    return { kind, label, source: { kind: "file", path } };
  }
  return missing(state === "ambiguous" ? "ambiguous name" : state === "not_found" ? "not found" : "nobs failed");
}

/**
 * Returns the main page of a found part page, such as `DESIGN-Retry.md`
 * for `DESIGN-Retry - UI.md` in the same folder, so a card that links
 * only a part still lists its doc. A note with no main page beside it
 * is returned as it is.
 */
async function findMainPage(note: Artifact): Promise<Artifact> {
  const source = note.source;
  if (source.kind !== "file") return note;
  if (note.kind === "plan") return note;
  const folder = dirname(source.path);
  const name = basename(source.path, ".md");
  // The shortest name first, so `DESIGN-A - B - C` belongs to `DESIGN-A` when both `DESIGN-A` and `DESIGN-A - B` exist.
  for (let at = name.indexOf(" - "); at !== -1; at = name.indexOf(" - ", at + 1)) {
    const mainName = name.slice(0, at);
    const path = join(folder, `${mainName}.md`);
    const isFile = await stat(path).then((info) => info.isFile(), () => false);
    if (isFile) return { kind: note.kind, label: makeNoteLabel(mainName), source: { kind: "file", path } };
  }
  return note;
}

/**
 * Returns a found design doc or research note with its part pages in
 * `parts`. A part is a note in the same folder named `<main> - <part>.md`.
 * A folder or main page that cannot be read gives the main page alone.
 */
async function addDocParts(main: Artifact): Promise<Artifact> {
  if (main.kind === "plan" || main.source.kind !== "file") return main;
  const mainPath = main.source.path;
  const folder = dirname(mainPath);
  const mainName = basename(mainPath, ".md");
  const names = await readdir(folder).catch((): string[] => []);
  const parts = names
    .filter((name) => name.startsWith(`${mainName} - `) && name.endsWith(".md"))
    .map((name) => basename(name, ".md"));
  if (parts.length === 0) return main;
  const mainText = await readFile(mainPath, "utf8").catch(() => "");
  const ordered = orderDocParts(parts, mainText.split("\n"));
  return {
    ...main,
    parts: ordered.map((name): Artifact => ({ kind: main.kind, label: makeNoteLabel(name), source: { kind: "file", path: join(folder, `${name}.md`) } })),
  };
}

/**
 * Returns a filter that keeps the first row of each file, or of each
 * missing label, so a file that several sessions or cards name lists
 * once, under the first session.
 */
function makeRepeatFilter(): (artifact: Artifact) => boolean {
  const seen = new Set<string>();
  return (artifact) => {
    const id = artifact.source.kind === "file" ? artifact.source.path : `missing ${artifact.kind} ${artifact.label}`;
    if (seen.has(id)) return false;
    seen.add(id);
    return true;
  };
}

/** Reports whether a real path sits inside the vault folder, so `/vault2/x` is outside `/vault`. */
export function isInsideVault(realPath: string, vault: string | null): boolean {
  if (vault === null) return false;
  const inside = relative(vault, realPath);
  const isAbove = inside === ".." || inside.startsWith(`..${sep}`);
  return inside !== "" && !isAbove && !isAbsolute(inside);
}

/** The lines of an artifact, or why it could not be read. */
export type ArtifactRead = { ok: true; lines: string[] } | { ok: false; message: string };

/**
 * Resolves the path, refuses anything outside the vault folder or over
 * the size cap, and reads it as UTF-8 text. Terminal control codes become `?`, so an artifact cannot
 * move the cursor or change colors on the screen.
 */
export async function readArtifact(path: string, vault: string | null): Promise<ArtifactRead> {
  let real: string;
  try {
    real = await realpath(path);
  } catch {
    return { ok: false, message: `${basename(path)} is gone` };
  }
  if (!isInsideVault(real, vault)) return { ok: false, message: `${basename(path)} is outside the vault` };
  try {
    const info = await stat(real);
    if (info.size > MAX_ARTIFACT_BYTES) return { ok: false, message: `${basename(path)} is too large to read here` };
    const text = await readFile(real, "utf8");
    // The newline that ends the last line starts no line of its own.
    const lines = text.replace(/\r?\n$/, "").split(/\r?\n/);
    return { ok: true, lines: lines.map(cleanLine) };
  } catch (error) {
    return { ok: false, message: `cannot read ${basename(path)}: ${String(error)}` };
  }
}

/** Replaces tabs with two spaces and every other control character with `?`. */
function cleanLine(line: string): string {
  return line.replace(/\t/g, "  ").replace(/[\x00-\x1f\x7f-\x9f]/g, "?");
}

/** Returns a function that runs each job it gets with at most `limit` running at once, in the order they came. */
function makeSlots(limit: number): <R>(job: () => Promise<R>) => Promise<R> {
  let running = 0;
  const waiting: (() => void)[] = [];
  return async <R>(job: () => Promise<R>): Promise<R> => {
    if (running >= limit) await new Promise<void>((resolve) => waiting.push(resolve));
    else running += 1;
    try {
      return await job();
    } finally {
      // The slot passes straight to the next job in line, so a new job cannot take it first.
      const next = waiting.shift();
      if (next === undefined) running -= 1;
      else next();
    }
  };
}

/**
 * Returns the kept read of `key`, or starts `read` and keeps it. Two
 * lists that ask at once share one read. A result that `keep` rejects,
 * or a throw, is forgotten once it ends.
 */
function keepRead<T>(kept: Map<string, Promise<T>>, key: string, read: () => Promise<T>, keep: (value: T) => boolean): Promise<T> {
  const known = kept.get(key);
  if (known !== undefined) return known;
  const reading = read();
  kept.set(key, reading);
  const forget = (): void => {
    if (kept.get(key) === reading) kept.delete(key);
  };
  reading.then((value) => (keep(value) ? undefined : forget()), forget);
  return reading;
}

/** Returns a command's last stderr line without the `hub: ` prefix, or that it failed. */
function describeExecError(stderr: string, command: string): string {
  const lines = stderr
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
  return lines.at(-1)?.replace(/^hub: /, "") ?? `${command} failed`;
}

/** Parses JSON, or returns undefined for text that is not JSON. */
function parseJson(text: string): unknown {
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return undefined;
  }
}

/** Reports whether a value is a plain object, so its fields can be read. */
function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
