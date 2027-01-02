/**
 * Delivers a comment, an approval or a rejection to an artifact's owner.
 * Unowned artifacts and artifacts owned by this hub deliver straight to
 * this hub's Pi chat via `deliverToHub`. Artifacts owned by a worker or
 * another running hub go through `hub send`, falling back to this hub's
 * chat only when `hub send` reports that the session is gone. Kept apart
 * from `artifact-viewer.ts`, which needs Pi, so `node --test` loads it.
 */
import {
  buildCommentMessage,
  buildDecisionMessage,
  buildHubCommentMessage,
  buildHubDecisionMessage,
  type CommentTarget,
  type DecisionTarget,
  readSendResult,
  type SendResult,
} from "./artifacts.ts";
import type { Exec } from "./board.ts";

/** A held message may first reopen a parked session in a new tab, which takes a while. */
const SEND_TIMEOUT_MS = 60_000;

/** Delivers a follow-up message into the running hub's Pi chat. */
export type DeliverToHub = (text: string) => void;

/** Reports whether feedback for `session` belongs to this hub's own Pi chat. */
export function isOwnHubSession(session: string | null, ownSession: string | null): boolean {
  if (session === null) return true;
  return ownSession !== null && session === ownSession;
}

/** Sends a comment to this hub's chat or to the owning session via `hub send`. */
export async function sendComment(
  target: CommentTarget,
  ownSession: string | null,
  run: string | null,
  exec: Exec,
  deliverToHub: DeliverToHub,
): Promise<SendResult> {
  if (isOwnHubSession(target.session, ownSession)) {
    const hubText = buildHubCommentMessage(target);
    if (hubText === null) return { outcome: "not-sent", line: "the comment is blank" };
    return deliverMessageToHub(deliverToHub, hubText, "sent to the hub chat");
  }
  const session = target.session as string;
  const message = buildCommentMessage(target);
  if (message === null) return { outcome: "not-sent", line: "the comment is blank" };
  const sent = await sendSessionMessage(session, message, run, exec);
  if (isGoneSessionResult(sent)) {
    const fallback = buildHubCommentMessage(target, session);
    if (fallback !== null) {
      return deliverMessageToHub(deliverToHub, fallback, "session gone; sent to the hub chat");
    }
  }
  return sent;
}

/** Sends an approval or rejection to this hub's chat or to the owning session via `hub send`. */
export async function sendDecision(
  target: DecisionTarget,
  ownSession: string | null,
  run: string | null,
  exec: Exec,
  deliverToHub: DeliverToHub,
): Promise<SendResult> {
  if (isOwnHubSession(target.session, ownSession)) {
    return deliverMessageToHub(deliverToHub, buildHubDecisionMessage(target), "sent to the hub chat");
  }
  const session = target.session as string;
  const sent = await sendSessionMessage(session, buildDecisionMessage(target), run, exec);
  if (isGoneSessionResult(sent)) {
    return deliverMessageToHub(
      deliverToHub,
      buildHubDecisionMessage(target, session),
      "session gone; sent to the hub chat",
    );
  }
  return sent;
}

/** Reports whether `hub send` rejected delivery solely because the session no longer exists. */
function isGoneSessionResult(result: SendResult): boolean {
  const isNotSent = result.outcome === "not-sent";
  const isGone = result.line.includes("the session is gone");
  return isNotSent && isGone;
}

/** Delivers text to this hub's Pi chat, reading any throw as `unsure`. */
function deliverMessageToHub(deliverToHub: DeliverToHub, text: string, okLine: string): SendResult {
  try {
    deliverToHub(text);
    return { outcome: "sent", line: okLine };
  } catch (error) {
    return { outcome: "unsure", line: `could not reach the hub chat (${String(error)})` };
  }
}

/**
 * Runs `hub send` and maps the result with `readSendResult`. Passes
 * `--run` when a run folder is known. A throw reads as `unsure`.
 */
async function sendSessionMessage(
  session: string,
  message: string,
  run: string | null,
  exec: Exec,
): Promise<SendResult> {
  const args = ["send", session, message];
  if (run !== null) args.push("--run", run);
  try {
    const result = await exec("hub", args, { timeout: SEND_TIMEOUT_MS });
    return readSendResult(result.code, result.stdout, result.stderr, result.killed);
  } catch (error) {
    return readSendResult(1, "", String(error), false);
  }
}
