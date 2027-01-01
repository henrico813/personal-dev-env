/**
 * Saves the answer the user picked in the /q list, with
 * `hub answer -- KEY Qn ANSWER` for a card question or
 * `hub answer --wait ID -- ANSWER` for a session question. For a card
 * question it works out from the echo or stderr what reached the card.
 * It tells the hub agent with a `hub-answer` message. Nothing is
 * imported from Pi at run time, so `node --test` runs its tests. Start
 * with `saveAnswer`, which never runs `hub answer` twice for one pick.
 */
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { type Choice, type Exec, type Question, readErrorLine, type SessionQuestion } from "./board.ts";

/** The custom message type of the answer message. */
export const ANSWER_MESSAGE_TYPE = "hub-answer";

/**
 * Tells the herdr-hub skill that this hub's screen shows all that waits
 * on the user. index.ts adds it to the system prompt of each turn the
 * user starts, and the answer message carries it too, since Pi skips
 * `before_agent_start` for the turn that message starts.
 */
export const PROMPT_LINE =
  "This hub's screen shows all that waits on the user: a board strip and the /q list of questions. " +
  "Do not paste hub waiting output; name a question by its title and its card key or session.";

/** `hub answer` reads and writes the card twice through `card`. */
const ANSWER_TIMEOUT_MS = 60_000;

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
