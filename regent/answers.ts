/**
 * Turns a key press into a choice and saves the answer, with
 * `hub answer -- KEY Qn ANSWER` for a card question or
 * `hub answer --wait ID -- ANSWER` for a session question. For a card
 * question it works out from the echo or stderr what reached the card.
 * It tells the hub agent with a `hub-answer` message, turns the wait
 * list into one `/q` screen per wait, and runs the hub command a key
 * stands for. Nothing is imported from Pi at run time, so `node --test`
 * runs its tests. Start with `listWaitScreens`, then `saveAnswer`, which
 * never runs `hub answer` twice for one pick.
 */
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { type Board, type Choice, type Exec, type Question, readErrorLine, type SessionQuestion, type Wait } from "./board.ts";

/** The custom message type of the answer message. */
export const ANSWER_MESSAGE_TYPE = "hub-answer";

/**
 * Tells the herdr-hub skill that this hub's screen shows all that waits
 * on the user. index.ts adds it to the system prompt of each turn the
 * user starts, and the answer message carries it too, since Pi skips
 * `before_agent_start` for the turn that message starts.
 */
export const PROMPT_LINE =
  "This hub's screen shows all that waits on the user: a board strip and the /q and /qq screens. " +
  "Do not paste hub waiting output; name a question by its title and its card key or session.";

/** `hub answer` reads and writes the card twice through `card`. */
const ANSWER_TIMEOUT_MS = 60_000;

/** `hub go` and `hub unflag` each make a few Herdr calls; this leaves room for a slow one. */
const ACT_TIMEOUT_MS = 30_000;

/** The reason `x` gives `hub unflag`, which the wait log keeps. */
export const END_REASON = "ended by the user";

/** What the user picked, a choice or one line in their own words. */
export type PickedAnswer = { kind: "choice"; choice: Choice } | { kind: "typed"; text: string };

/** What reached the card. */
export type SaveOutcome =
  | { kind: "saved" }
  | { kind: "saved-with-note"; note: string }
  | { kind: "kept"; reason: string };

/** The answer message's `details`. */
export interface AnswerDetails {
  /** The card key, or the session's name for a session question. */
  key: string;
  title: string;
  /** The choice label, or null for an answer in the user's words. */
  label: string | null;
  text: string;
  note: string | null;
  /** The session question's wait ID, such as `sq:7`. Messages of a card question leave it out. */
  wait?: string;
}

/**
 * One `/q` screen, which holds a card question, a session question, or
 * any other wait with the line that says what acts on it, such as
 * `pde-pr-approve 0d4c1c57b6` for an approval.
 */
export type WaitScreen =
  | { kind: "question"; wait: Wait; question: Question }
  | { kind: "session_question"; wait: Wait; question: SessionQuestion }
  | { kind: "other"; wait: Wait; detail: string | null };

/** What a key did, with the line to show and whether the board must be read again. */
export interface ActResult { ok: boolean; line: string; reread: boolean }

/**
 * Returns the choice `key` picks. A letter matches a label in any case.
 * A digit matches a digit label, or picks by place when the labels are
 * letters, so `2` picks choice B. Any other key gives null.
 */
export function findChoiceByKey(question: { choices: Choice[] }, key: string): Choice | null {
  const byLabel = question.choices.find(
    (choice) => choice.label.toLowerCase() === key.toLowerCase(),
  );
  if (byLabel !== undefined) return byLabel;
  const labelsAreLetters = question.choices.every((choice) => /^[A-Za-z]/.test(choice.label));
  if (labelsAreLetters && /^[1-9]$/.test(key)) return question.choices[Number(key) - 1] ?? null;
  return null;
}

/**
 * Runs `hub answer` once and says what reached the card. Only a run
 * that exits 0 surely saved. A partly done run or a timeout may have
 * saved, so it gives a note for the hub agent. Any other failure left
 * the card unchanged.
 */
export async function saveAnswer(
  exec: Exec,
  question: Question,
  pick: PickedAnswer,
): Promise<SaveOutcome> {
  const answer = pick.kind === "choice" ? pick.choice.label : pick.text;
  // Without `--`, a typed answer such as `-1 day` reads as a flag.
  const args = ["answer", "--", question.key, `Q${question.card_number}`, answer];
  const run = await exec("hub", args, { timeout: ANSWER_TIMEOUT_MS });
  // A killed run can still report code 0, so `killed` comes first.
  if (run.killed) {
    return { kind: "saved-with-note", note: "hub answer timed out; check the card before you relay it" };
  }
  if (run.code === 0) {
    // `hub answer KEY Qn` finds the question by number alone, so a
    // hand-typed item whose number shifted gets the answer instead.
    const echoTitle = readEchoTitle(run.stdout, answer);
    if (echoTitle === question.title) return { kind: "saved" };
    const named = echoTitle ?? run.stdout.trim();
    return { kind: "saved-with-note", note: `saved on a different question: ${named}; tell the hub` };
  }
  // Only a partly done run prints ", but", after it added the answer.
  if (run.stderr.includes(", but ")) {
    return { kind: "saved-with-note", note: `saved, but ${question.key} still shows it open; tell the hub` };
  }
  return { kind: "kept", reason: readErrorLine(run.stderr) ?? `hub answer exited ${run.code}` };
}

/**
 * Runs `hub answer --wait ID` once for a session question. The wait ID
 * names one question, so no echo check is needed. Exit 0 saved, a
 * timeout may have saved, and any other failure kept the wait open.
 */
export async function saveSessionAnswer(
  exec: Exec,
  question: SessionQuestion,
  pick: PickedAnswer,
): Promise<SaveOutcome> {
  const answer = pick.kind === "choice" ? pick.choice.label : pick.text;
  const args = ["answer", "--wait", question.id, "--", answer];
  const run = await exec("hub", args, { timeout: ANSWER_TIMEOUT_MS });
  if (run.killed) {
    // A saved answer ends the wait, so a wait still listed was not saved.
    const note = `hub answer timed out; relay it only if hub waiting no longer lists '${question.title}' from ${question.session}`;
    return { kind: "saved-with-note", note };
  }
  if (run.code === 0) return { kind: "saved" };
  return { kind: "kept", reason: readErrorLine(run.stderr) ?? `hub answer exited ${run.code}` };
}

/**
 * Sends the answer message, which wakes an idle hub agent. A busy agent
 * gets it once it has no more tool calls, so it never cuts into a relay.
 */
export function sendAnswerMessage(
  pi: ExtensionAPI,
  question: Question | SessionQuestion,
  pick: PickedAnswer,
  note: string | null,
): void {
  const owner = "id" in question ? { key: question.session, wait: question.id } : { key: question.key };
  const details: AnswerDetails = {
    ...owner,
    title: question.title,
    label: pick.kind === "choice" ? pick.choice.label : null,
    text: pick.kind === "choice" ? pick.choice.text : pick.text,
    note,
  };
  pi.sendMessage(
    { customType: ANSWER_MESSAGE_TYPE, content: formatAnswerMessage(details), display: true, details },
    { triggerTurn: true, deliverAs: "followUp" },
  );
}

/** Returns the text the hub agent reads, naming the question by title. */
export function formatAnswerMessage(details: AnswerDetails): string {
  const answer = details.label === null ? details.text : `${details.label}: ${details.text}`;
  const isCardQuestion = details.wait === undefined;
  const asker = isCardQuestion ? "card" : "session";
  const savedIn = isCardQuestion ? "on the card" : "in the wait log";
  // A note means the answer may be missing or on another question.
  const lead =
    details.note === null
      ? `The user answered a ${asker} question in an answer screen. It is saved ${savedIn}.`
      : `The user answered a ${asker} question; read the note before you relay it.`;
  const owner = isCardQuestion ? [`Card: ${details.key}`] : [`Session: ${details.key}`, `Wait: ${details.wait}`];
  const lines = [
    lead,
    ...owner,
    `Question: ${details.title}`,
    `Answer: ${answer}`,
  ];
  if (details.note !== null) lines.push(`Note: ${details.note}`);
  const relayTo = isCardQuestion ? "the card's worker" : "the session";
  lines.push(`Relay it to ${relayTo} as herdr-hub says. Do not run hub answer.`, PROMPT_LINE);
  return lines.join("\n");
}

/**
 * Returns one screen per wait of `board.waits`, in list order, without
 * the waits `isHidden` names. A question wait whose question row the
 * reply left out shows as any other wait, so no wait is skipped.
 */
export function listWaitScreens(board: Board, isHidden: (wait: Wait) => boolean): WaitScreen[] {
  return board.waits.filter((wait) => !isHidden(wait)).map((wait) => makeWaitScreen(board, wait));
}

/**
 * Returns the session `g` goes to, from the hub's `answer_with` such as
 * `go docs-fix`, or null when the wait offers no `g`.
 */
export function findGoTarget(wait: Wait): string | null {
  return /^go (\S+)$/.exec(wait.answer_with)?.[1] ?? null;
}

/**
 * Returns the session whose flag wait `x` ends, or null. Only a flag
 * wait's ID starts with `flag:`, so a blocked pane gets no `x`.
 */
export function findFlagSession(wait: Wait): string | null {
  return wait.id.startsWith("flag:") ? wait.session : null;
}

/**
 * Returns the proposal that Enter opens in /qg, `0a1b` for the wait
 * `proposal:0a1b`, or null for any other wait.
 */
export function findProposalToOpen(wait: Wait): string | null {
  return /^proposal:(\S+)$/.exec(wait.id)?.[1] ?? null;
}

/**
 * Returns the rows of a wait that is not a question, none wider than
 * `width`. A flag wait at 40 columns draws as
 *
 *     5 of 9 · tab · asked 10:02
 *     pr-160-review
 *     approve the proposed PR text for
 *     #160 in its pane
 *
 *     g go to tab   x end wait   h l
 */
export function drawWait(screen: WaitScreen, place: { index: number; total: number }, width: number, now: Date): string[] {
  const { wait } = screen;
  const asked = wait.asked_at === null ? [] : [`asked ${describeAskedAt(wait.asked_at, now)}`];
  const heading = [`${place.index + 1} of ${place.total}`, wait.kind, ...asked].join(" · ");
  const owner = wait.session ?? wait.card;
  const ownerRows = owner === null ? [] : [cutRow(owner, width)];
  // A gone session's flag wait has `hub unflag` in place of `go <name>`.
  const gone = wait.answer_with.startsWith("hub unflag") ? ["session gone"] : [];
  const detail = screen.kind === "other" && screen.detail !== null ? wrapWords(screen.detail, width) : [];
  return [
    cutRow(heading, width),
    ...ownerRows,
    ...wrapWords(wait.text, width),
    ...gone,
    ...detail,
    "",
    cutRow(describeWaitKeys(wait), width),
  ];
}

/**
 * Runs the hub command a key stands for on `wait`. `g` runs
 * `hub go <name>`, and `x`, after the screen's confirm line, runs
 * `hub unflag <name> --why END_REASON`. A key the wait does not offer
 * runs nothing.
 */
export async function actOnWait(wait: Wait, key: string, exec: Exec): Promise<ActResult> {
  const args = findKeyCommand(wait, key);
  if (args === null) return { ok: false, line: `${key} does nothing on this wait`, reread: false };
  const run = await exec("hub", args, { timeout: ACT_TIMEOUT_MS });
  const command = `hub ${args[0]}`;
  // A killed run can still report code 0, so `killed` comes first.
  if (run.killed) return { ok: false, line: `${command} timed out; press r`, reread: true };
  if (run.code !== 0) return { ok: false, line: readErrorLine(run.stderr) ?? `${command} exited ${run.code}`, reread: false };
  const ended = key === "x";
  return { ok: true, line: run.stdout.trim().split("\n")[0] ?? "", reread: ended };
}

/**
 * Returns the hub arguments for `key` on `wait`, such as
 * `["go", "docs-fix"]`, or null when the wait does not offer the key.
 */
function findKeyCommand(wait: Wait, key: string): string[] | null {
  const target = key === "g" ? findGoTarget(wait) : null;
  if (target !== null) return ["go", target];
  const flagged = key === "x" ? findFlagSession(wait) : null;
  if (flagged !== null) return ["unflag", flagged, "--why", END_REASON];
  return null;
}

/** Returns the screen for one wait, joined to its question row when it has one. */
function makeWaitScreen(board: Board, wait: Wait): WaitScreen {
  if (wait.kind === "question") {
    const question = board.questions.find((row) => `${row.key}:${row.card_number}` === wait.id);
    if (question !== undefined) return { kind: "question", wait, question };
  }
  if (wait.kind === "session_question") {
    const question = board.session_questions.find((row) => row.id === wait.id);
    if (question !== undefined) return { kind: "session_question", wait, question };
  }
  return { kind: "other", wait, detail: findWaitDetail(board, wait) };
}

/**
 * Returns the line that says what acts on a wait with no key of its
 * own, or null when `g` or `x` acts on it. An approval names the
 * approval command; a card or review wait adds its card's next step.
 */
function findWaitDetail(board: Board, wait: Wait): string | null {
  const hasGo = findGoTarget(wait) !== null;
  const hasEnd = findFlagSession(wait) !== null;
  const opensProposal = findProposalToOpen(wait) !== null;
  if (hasGo || hasEnd || opensProposal) return null;
  if (wait.kind === "approval") {
    const ref = wait.id.replace(/^apv:/, "");
    const approval = board.pending_approvals.find((row) => row.ref === ref);
    if (approval !== undefined) return `pde-pr-approve ${approval.id}`;
  }
  const nextStep = board.cards.find((card) => card.key === wait.card)?.next_detail ?? null;
  const isNewDetail = nextStep !== null && nextStep !== wait.answer_with;
  return isNewDetail ? `${wait.answer_with}; ${nextStep}` : wait.answer_with;
}

/** Returns the keys row, such as `g go to tab   x end wait   h l`. */
function describeWaitKeys(wait: Wait): string {
  const go = findGoTarget(wait) === null ? [] : ["g go to tab"];
  const end = findFlagSession(wait) === null ? [] : ["x end wait"];
  const open = findProposalToOpen(wait) === null ? [] : ["Enter opens /qg"];
  return [...go, ...end, ...open, "h l"].join("   ");
}

/**
 * Returns when a wait was asked, `10:02` for today in the PC's zone,
 * or the day, such as `2026-12-14`, for an earlier one.
 */
function describeAskedAt(askedAt: string, now: Date): string {
  const at = new Date(askedAt);
  if (Number.isNaN(at.getTime())) return askedAt;
  const pad = (value: number): string => String(value).padStart(2, "0");
  const day = (time: Date): string => `${time.getFullYear()}-${pad(time.getMonth() + 1)}-${pad(time.getDate())}`;
  return day(at) === day(now) ? `${pad(at.getHours())}:${pad(at.getMinutes())}` : day(at);
}

/** Wraps `text` at spaces into rows of at most `width` columns, and splits a longer word. */
function wrapWords(text: string, width: number): string[] {
  const rows: string[] = [];
  let row = "";
  for (const word of text.split(/\s+/).filter((part) => part !== "")) {
    const joined = row === "" ? word : `${row} ${word}`;
    if (joined.length <= width) {
      row = joined;
      continue;
    }
    if (row !== "") rows.push(row);
    row = word;
    while (row.length > width) {
      rows.push(row.slice(0, width));
      row = row.slice(width);
    }
  }
  if (row !== "") rows.push(row);
  return rows;
}

/** Cuts `row` to `width` columns, with `~` in the last one when it was longer. */
function cutRow(row: string, width: number): string {
  return row.length > width ? `${row.slice(0, Math.max(0, width - 1))}~` : row;
}

/**
 * Returns the title an echo names, such as `Old logs?` from
 * `DEMO-102 Q1 answered 'Old logs?': A`, or null for another line.
 */
function readEchoTitle(stdout: string, answer: string): string | null {
  const line = stdout.trim().split("\n")[0] ?? "";
  const quoted = /^\S+ Q\d+ answered '(.*)$/.exec(line)?.[1];
  const end = `': ${answer}`;
  if (quoted === undefined || !quoted.endsWith(end)) return null;
  return quoted.slice(0, -end.length);
}
