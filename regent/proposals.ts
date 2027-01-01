/**
 * The logic of the /qg screen, which shows one proposal at a time. A
 * proposal is a suggestion that `hub groom` saved. A refinement rewrites
 * a draft card, and a new-card proposal suggests a card that does not
 * exist yet. Nothing is imported from Pi at run time, so `node --test`
 * runs its tests. Start with `readProposals`, then `drawProposal` and
 * `decideProposal`.
 */
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type ActResult, type Exec, readErrorLine } from "./board.ts";
import { wrapWords } from "./help.ts";

/** One proposal as `hub proposal list --json` gives it. */
export interface ProposalCard {
  id: string;
  kind: "refinement" | "new_card";
  /** The draft's key, or null for a new card. */
  card: string | null;
  title: string;
  context: string;
  acceptance_criteria: string[];
  checks: string[];
  evidence: string[];
  /** The proposal as card text, which `e` opens and `hub proposal edit` reads back. */
  text: string;
  /** The card's present Context and criteria, which `d` shows, or null for a new card or a card hub could not read. */
  draft: { context: string; acceptance_criteria: string } | null;
}

/** What the user decided on one proposal, after the confirm line. */
export type ProposalChoice = { kind: "accept"; toTodo: boolean } | { kind: "edit"; file: string } | { kind: "decline"; reason: string };

/** Which text the screen shows, the proposal or the card as it is now. */
export type ProposalView = "proposal" | "draft";

/** The rows of one proposal. `top` stays in view and `text` scrolls. */
export interface ProposalRows { top: string[]; text: string[] }

/** The editor to run, such as `nvim` with `["-u", "NONE"]`. */
export interface Editor { command: string; args: string[] }

/** What the editor handoff needs of Pi's terminal and of `spawnSync`, so tests can fake both. */
export interface Terminal {
  stop(): void;
  start(): void;
  write(text: string): void;
  spawn(command: string, args: string[], options: { stdio: "inherit" }): { status: number | null; error?: Error };
}

/** The line shown when the proposal on screen changed or left before its decision ran. */
export const CHANGED_LINE = "proposal changed; read it again";

/** Accept writes the card through `card`, and the list reads up to five drafts. */
const HUB_TIMEOUT_MS = 60_000;

/** Clears the screen before the editor draws. */
const CLEAR_SCREEN = "\x1b[2J\x1b[H";

/** Reads the waiting proposals, or returns why the read failed. */
export async function readProposals(exec: Exec): Promise<ProposalCard[] | string> {
  const run = await exec("hub", ["proposal", "list", "--json"], { timeout: HUB_TIMEOUT_MS });
  if (run.killed) return "hub proposal list timed out; press r";
  if (run.code !== 0) return readErrorLine(run.stderr) ?? `hub proposal list exited ${run.code}`;
  return parseProposals(run.stdout);
}

/** Returns the proposals in `stdout`, or why it is not a proposal list. */
export function parseProposals(stdout: string): ProposalCard[] | string {
  let reply: unknown;
  try {
    reply = JSON.parse(stdout);
  } catch {
    return "bad reply: not JSON";
  }
  if (!Array.isArray(reply)) return "bad reply: not a JSON list";
  const proposals: unknown[] = reply;
  return proposals.every(isProposalCard) ? proposals : "update hub: a proposal lacks a field";
}

/**
 * Returns the rows of `proposal` at `width`. They hold the card key or
 * `[NEW CARD]` with the place, the title, then the suggested Context,
 * the evidence, the criteria and the checks. The draft view shows the
 * card's present Context and criteria in their place.
 */
export function drawProposal(proposal: ProposalCard, place: { index: number; total: number }, width: number, view: ProposalView): ProposalRows {
  const where = `${place.index + 1} of ${place.total}`;
  const name = proposal.card ?? "[NEW CARD]";
  const label = view === "draft" ? `${name} present draft` : name;
  const room = Math.max(1, width - where.length - 1);
  const left = label.length > room ? `${label.slice(0, room - 1)}~` : label;
  const heading = `${left}${" ".repeat(Math.max(1, width - left.length - where.length))}${where}`;
  const top = [heading, ...wrapParagraphs(proposal.title, width)];
  return { top, text: view === "draft" ? drawDraft(proposal, width) : drawSuggestion(proposal, width) };
}

/**
 * Returns the question after `a` on a rewrite, such as
 * `Move DEMO-12 to todo? y/n`, or null for a new card, which has no key
 * and stays a draft.
 */
export function askMoveToTodo(proposal: ProposalCard): string | null {
  const key = proposal.card;
  if (key === null) return null;
  return `Move ${key} to todo? y/n`;
}

/**
 * Returns what a key does on the question of `askMoveToTodo`, as in
 * vim's confirm prompt. `y` accepts and moves the card to todo, `n`
 * accepts and keeps the draft, Esc goes `back`, and any other key does
 * nothing, so null.
 */
export function answerMoveToTodo(key: string | null, isEscape: boolean): ProposalChoice | "back" | null {
  if (key === "y") return { kind: "accept", toTodo: true };
  if (key === "n") return { kind: "accept", toTodo: false };
  return isEscape ? "back" : null;
}

/**
 * Runs `hub proposal accept`, `edit` or `decline` after the confirm
 * line. Before an accept it reads the list again and runs nothing when
 * the proposal differs from `shown`, since accept takes only the ID. A
 * killed run counts as timed out even with code 0, and reads the list
 * again. Of the other failures only exit 3, a refusal, does, since the
 * proposal may be stale or gone.
 */
export async function decideProposal(shown: ProposalCard, choice: ProposalChoice, exec: Exec): Promise<ActResult> {
  if (choice.kind === "accept") {
    const proposals = await readProposals(exec);
    if (typeof proposals === "string") return { ok: false, line: proposals, reread: false };
    const listed = proposals.find((proposal) => proposal.id === shown.id);
    if (!isSameProposal(shown, listed)) return { ok: false, line: CHANGED_LINE, reread: true };
  }
  const args = listDecisionArgs(shown.id, choice);
  const run = await exec("hub", args, { timeout: HUB_TIMEOUT_MS });
  const command = `hub proposal ${choice.kind}`;
  if (run.killed) return { ok: false, line: `${command} timed out; press r`, reread: true };
  if (run.code !== 0) return { ok: false, line: readErrorLine(run.stderr) ?? `${command} exited ${run.code}`, reread: run.code === 3 };
  return { ok: true, line: run.stdout.trim().split("\n")[0] ?? "", reread: true };
}

/** Returns the editor that `$VISUAL`, else `$EDITOR`, else `vi` names, split on spaces with no shell. */
export function pickEditor(env: Record<string, string | undefined>): Editor {
  const [command = "vi", ...args] = (env.VISUAL || env.EDITOR || "vi").split(" ").filter((word) => word !== "");
  return { command, args };
}

/**
 * Hands the terminal to the editor on `file` and takes it back, even
 * when the editor cannot start. Returns null when the editor exited 0,
 * else the line to show.
 */
export function runEditor(terminal: Terminal, editor: Editor, file: string): string | null {
  const { command, args } = editor;
  terminal.stop();
  try {
    terminal.write(CLEAR_SCREEN);
    const run = terminal.spawn(command, [...args, file], { stdio: "inherit" });
    if (run.error !== undefined) return `${command} did not start: ${run.error.message}`;
    return run.status === 0 ? null : `${command} exited ${run.status ?? "on a signal"}; not saved`;
  } finally {
    terminal.start();
  }
}

/** Makes the folder of this /qg screen's edit copies under `~/.local/state/pde/hub`, such as `qg-Ab12Cd`. */
export function makeEditFolder(home: string): string {
  const state = join(home, ".local/state/pde/hub");
  mkdirSync(state, { recursive: true });
  return mkdtempSync(join(state, "qg-"));
}

/** Returns the path of the edit copy of `proposal`, written only when missing, so a refused edit opens the user's own text again. */
export function writeEditCopy(folder: string, proposal: ProposalCard): string {
  const file = join(folder, `${proposal.id}.md`);
  if (!existsSync(file)) writeFileSync(file, proposal.text);
  return file;
}

/** Returns the hub arguments of `choice`, such as `["proposal", "accept", "0a1b", "--to-todo"]`. */
function listDecisionArgs(id: string, choice: ProposalChoice): string[] {
  if (choice.kind === "accept") return ["proposal", "accept", id, ...(choice.toTodo ? ["--to-todo"] : [])];
  if (choice.kind === "edit") return ["proposal", "edit", id, choice.file];
  return ["proposal", "decline", id, "--reason", choice.reason];
}

/** Returns true when `listed` holds every field the screen showed of `shown`. */
function isSameProposal(shown: ProposalCard, listed: ProposalCard | undefined): boolean {
  if (listed === undefined) return false;
  const describe = (proposal: ProposalCard): string =>
    JSON.stringify([proposal.kind, proposal.card, proposal.text, proposal.evidence]);
  return describe(shown) === describe(listed);
}

/** Returns the suggested Context, evidence, criteria and checks. */
function drawSuggestion(proposal: ProposalCard, width: number): string[] {
  return [
    "Context",
    ...wrapParagraphs(proposal.context, width),
    "Evidence",
    ...proposal.evidence.flatMap((line) => wrapBullet(line, width)),
    "Criteria",
    ...proposal.acceptance_criteria.flatMap((line) => wrapBullet(line, width)),
    ...(proposal.checks.length === 0 ? [] : ["Checks", ...proposal.checks.flatMap((line) => wrapBullet(line, width))]),
  ];
}

/** Returns the card's present Context and criteria, or why there is none. */
function drawDraft(proposal: ProposalCard, width: number): string[] {
  const draft = proposal.draft;
  if (draft === null) {
    const why = proposal.card === null ? "A new card has no present draft." : "The card could not be read; press r.";
    return wrapParagraphs(why, width);
  }
  return ["Context", ...wrapParagraphs(draft.context, width), "Criteria", ...wrapParagraphs(draft.acceptance_criteria, width)];
}

/** Wraps each line of `text` on its own, leaving out blank lines. */
function wrapParagraphs(text: string, width: number): string[] {
  const lines = text.split("\n").map((line) => line.trim()).filter((line) => line !== "");
  return lines.flatMap((line) => wrapWords(line, width, ""));
}

/** Wraps `text` after `- `, with later rows under the text. */
function wrapBullet(text: string, width: number): string[] {
  const [first = "", ...rest] = wrapWords(text, Math.max(1, width - 2), "");
  return [`- ${first}`, ...rest.map((row) => `  ${row}`)];
}

/** Returns true when `value` is an object and not null. */
function isObject(value: unknown): value is object {
  return typeof value === "object" && value !== null;
}

/** Returns true when `value` has every field of a `ProposalCard`. */
function isProposalCard(value: unknown): value is ProposalCard {
  if (!isObject(value)) return false;
  const fields: Record<string, unknown> = { ...value };
  const isStrings = (field: unknown): boolean => Array.isArray(field) && field.every((item) => typeof item === "string");
  const hasKind = fields.kind === "refinement" || fields.kind === "new_card";
  const hasCard = typeof fields.card === "string" || fields.card === null;
  const hasText = [fields.id, fields.title, fields.context, fields.text].every((field) => typeof field === "string");
  const hasLists = [fields.acceptance_criteria, fields.checks, fields.evidence].every(isStrings);
  return hasKind && hasCard && hasText && hasLists && isDraft(fields.draft);
}

/** Returns true when `value` is null or a draft with a string Context and criteria. */
function isDraft(value: unknown): boolean {
  if (value === null) return true;
  if (!isObject(value)) return false;
  const fields: Record<string, unknown> = { ...value };
  return typeof fields.context === "string" && typeof fields.acceptance_criteria === "string";
}
