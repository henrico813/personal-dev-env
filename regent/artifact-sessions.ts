/**
 * Lists the hub's sessions, each one's card and the notes its reports
 * name, without `hub status`, which can take a minute. It reads Herdr's
 * agent list, the parked records, the board snapshot `hub board` saves,
 * and each session's reports in the run folder. It follows the card
 * rules of the hub's `sessions/facts.rs`, except that it never reads
 * every card to match a session ID, so a session found only that way
 * has no card here. Start with `readRunSessions`.
 */
import { readdir, readFile, stat } from "node:fs/promises";
import { join } from "node:path";
import type { Exec } from "./board.ts";
import { type Failure, parseReportNoteNames } from "./artifacts.ts";

const HERDR_TIMEOUT_MS = 5_000;
/** A card key, as the hub's `KEY_PATTERN` gives it, such as `ABC-12` or `DEMO-KB-007`. */
const KEY_PATTERN = "[A-Z][A-Z0-9]*-KB-[0-9]{3,}|[A-Z][A-Z0-9]{1,4}-[0-9]{1,5}";
const KEY_IN_NAME = new RegExp(`^(?:${KEY_PATTERN})\\b`, "i");
const KEY_IN_TEXT = new RegExp(`\\b(?:${KEY_PATTERN})\\b`, "gi");
/** Stages whose work is still open, as the hub's `is_work_open` says. */
const OPEN_STAGES = new Set(["Draft", "Todo", "Active"]);

/** A session, the card the hub would show for it or null, and the notes its reports name. */
export interface SessionCard {
  name: string;
  card: string | null;
  /** True when the board snapshot says the card is done or dropped, so its artifacts wait on no one. */
  cardClosed: boolean;
  /** Design doc and research note names from all of the session's reports, newest report first. */
  notes: string[];
}

/** Where the hub keeps its files on this PC. */
export interface HubPlaces {
  /** The hub's state folder, `~/.local/state/pde/hub`, which holds `parked/` and `board-snapshot.json`. */
  stateFolder: string;
  /** The Herdr pane of the hub itself, left out as `hub status` leaves out its caller. */
  ownPane: string | null;
}

/**
 * The card keys and stages from the board snapshot, or null when there
 * is none. `keys` holds every card, done and dropped ones too, and
 * `stages` only the cards on the board.
 */
interface Board {
  keys: Set<string>;
  stages: Map<string, string>;
}

/**
 * Returns every running session but the hub's own, then every parked
 * session that is not running again, each with its card and the notes
 * its reports name. Only a failed `herdr agent list` fails the list; a
 * missing parked folder, snapshot or report gives fewer cards and notes,
 * not a failure.
 */
export async function readRunSessions(run: string, exec: Exec, places: HubPlaces): Promise<SessionCard[] | Failure> {
  const agents = await listAgentNames(exec, places.ownPane);
  if (!Array.isArray(agents)) return agents;
  const [parked, board, reports] = await Promise.all([
    readParkedCards(join(places.stateFolder, "parked")),
    readBoardSnapshot(join(places.stateFolder, "board-snapshot.json")),
    listReportFiles(run),
  ]);
  const live = new Set(agents);
  const running = await Promise.all(
    agents.map(async (name): Promise<SessionCard> => {
      const texts = await readReportTexts(run, reports.get(name) ?? []);
      const card = chooseSessionCard(findKeyInName(name, board), findReportedKeys(texts[0] ?? "", board), board);
      return { name, card, cardClosed: isCardClosed(card, board), notes: parseReportNoteNames(texts.join("\n")) };
    }),
  );
  const stillParked = await Promise.all(
    parked
      .filter((record) => !live.has(record.name))
      .map(async (record): Promise<SessionCard> => {
        const texts = await readReportTexts(run, reports.get(record.name) ?? []);
        return { ...record, cardClosed: isCardClosed(record.card, board), notes: parseReportNoteNames(texts.join("\n")) };
      }),
  );
  return [...running, ...stillParked];
}

/** Returns the agent names from `herdr agent list`, without the hub's own pane, or the failure. */
async function listAgentNames(exec: Exec, ownPane: string | null): Promise<string[] | Failure> {
  const result = await exec("herdr", ["agent", "list"], { timeout: HERDR_TIMEOUT_MS });
  if (result.killed) return { ok: false, step: "sessions", message: "herdr agent list timed out" };
  if (result.code !== 0) return { ok: false, step: "sessions", message: lastLine(result.stderr) ?? "herdr agent list failed" };
  const parsed = parseJson(result.stdout);
  const answer = isRecord(parsed) ? parsed["result"] : undefined;
  const agents = isRecord(answer) ? answer["agents"] : undefined;
  if (!Array.isArray(agents)) return { ok: false, step: "sessions", message: "herdr agent list printed no agents" };
  return agents.flatMap((agent: unknown): string[] => {
    const hasName = isRecord(agent) && typeof agent["name"] === "string";
    const isOwnPane = isRecord(agent) && ownPane !== null && agent["pane_id"] === ownPane;
    return hasName && !isOwnPane ? [agent["name"] as string] : [];
  });
}

/** A parked session's name and the card its record names. */
type ParkedCard = Omit<SessionCard, "notes" | "cardClosed">;

/** Returns each parked record's name and card. A folder or file that cannot be read gives no record. */
async function readParkedCards(folder: string): Promise<ParkedCard[]> {
  const names = await readdir(folder).catch((): string[] => []);
  const records = await Promise.all(
    names
      .filter((name) => name.endsWith(".json"))
      .map(async (name): Promise<ParkedCard[]> => {
        const record = parseJson(await readFile(join(folder, name), "utf8").catch(() => ""));
        if (!isRecord(record) || typeof record["name"] !== "string") return [];
        return [{ name: record["name"], card: typeof record["card"] === "string" ? record["card"] : null }];
      }),
  );
  return records.flat().sort((a, b) => a.name.localeCompare(b.name));
}

/** Reads the card keys and the stages of the cards on the board that `hub board` last saved. */
async function readBoardSnapshot(path: string): Promise<Board | null> {
  const snapshot = parseJson(await readFile(path, "utf8").catch(() => ""));
  if (!isRecord(snapshot) || !Array.isArray(snapshot["card_keys"])) return null;
  const keys = new Set(snapshot["card_keys"].filter((key): key is string => typeof key === "string"));
  const cards = Array.isArray(snapshot["cards"]) ? snapshot["cards"] : [];
  const stages = new Map<string, string>();
  for (const card of cards) {
    const hasStage = isRecord(card) && typeof card["key"] === "string" && typeof card["stage"] === "string";
    if (hasStage) stages.set(card["key"] as string, card["stage"] as string);
  }
  return { keys, stages };
}

/** Groups the run folder's `report-NAME.*` files by NAME, archives included. */
async function listReportFiles(run: string): Promise<Map<string, string[]>> {
  const byName = new Map<string, string[]>();
  for (const file of await readdir(run).catch((): string[] => [])) {
    // Names hold no dot, so the name ends at the first one.
    const name = /^report-([^.]+)\./.exec(file)?.[1];
    if (name !== undefined) byName.set(name, [...(byName.get(name) ?? []), file]);
  }
  return byName;
}

/** Returns the text of each of a session's report files, newest first. A file that cannot be read gives empty text. */
async function readReportTexts(run: string, files: string[]): Promise<string[]> {
  const reports = await Promise.all(
    files.map(async (file) => {
      const path = join(run, file);
      const [time, text] = await Promise.all([stat(path).then((info) => info.mtimeMs, () => -1), readFile(path, "utf8").catch(() => "")]);
      return { time, text };
    }),
  );
  return reports.sort((a, b) => b.time - a.time).map((report) => report.text);
}

/**
 * Returns the board's keys that a report names, in the report's order.
 * Without a snapshot it returns none, since report text holds words
 * such as `UTF-8` that look like keys.
 */
function findReportedKeys(text: string, board: Board | null): string[] {
  if (board === null) return [];
  const keys = [...text.matchAll(KEY_IN_TEXT)].map((match) => match[0].toUpperCase());
  return [...new Set(keys)].filter((key) => board.keys.has(key));
}

/** Returns the card key a session name starts with, such as `ABC-12` for `abc-12-impl`, when the board has it. */
function findKeyInName(name: string, board: Board | null): string | null {
  const key = KEY_IN_NAME.exec(name)?.[0].toUpperCase() ?? null;
  return key !== null && isOnBoard(key, board) ? key : null;
}

/**
 * Reports whether a card is done or dropped. The snapshot lists every
 * card's key but gives a stage only to the cards on the board, so a
 * known key with no stage is closed. Without a snapshot no card is.
 */
function isCardClosed(card: string | null, board: Board | null): boolean {
  if (card === null) return false;
  if (board === null) return false;
  const isKnown = board.keys.has(card);
  const hasStage = board.stages.has(card);
  return isKnown && !hasStage;
}

/** Without a snapshot every key counts, and a key with no card later gives a `card show` missing row. */
function isOnBoard(key: string, board: Board | null): boolean {
  return board === null || board.keys.has(key);
}

/**
 * Keeps a session's own card while its work is open. Otherwise it takes
 * the first other card its newest report names that is open or in
 * review, as a worker may still merge for a card in review.
 */
function chooseSessionCard(own: string | null, reported: string[], board: Board | null): string | null {
  const stageOf = (key: string): string | undefined => board?.stages.get(key);
  const isOwnOpen = own !== null && (board === null || OPEN_STAGES.has(stageOf(own) ?? ""));
  if (isOwnOpen) return own;
  const others = reported.filter((key) => key !== own);
  const isStillWorked = (key: string): boolean => {
    const stage = stageOf(key) ?? "";
    return board === null || OPEN_STAGES.has(stage) || stage === "InReview";
  };
  return others.find(isStillWorked) ?? own;
}

/** Returns the last line of `text` that is not blank, or null. */
function lastLine(text: string): string | null {
  return (
    text
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean)
      .at(-1) ?? null
  );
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
