/**
 * Sends a comment, an approval or a rejection to the session whose row
 * the user picked, with `hub send NAME MESSAGE --run RUN`, the message as
 * one argument and no shell. Kept apart from `artifact-viewer.ts`, which
 * needs Pi, so plain `node --test` can load it.
 */
import { buildCommentMessage, buildDecisionMessage, type CommentTarget, type DecisionTarget, readSendResult, type SendResult } from "./artifacts.ts";
import type { Exec } from "./board.ts";

/** A held message may first reopen a parked session in a new tab, which takes a while. */
const SEND_TIMEOUT_MS = 60_000;

/** Sends a comment, or answers `not-sent` for a blank one. */
export async function sendComment(target: CommentTarget, run: string, exec: Exec): Promise<SendResult> {
  const message = buildCommentMessage(target);
  if (message === null) return { outcome: "not-sent", line: "the comment is blank" };
  return sendMessage(target.session, message, run, exec);
}

/** Sends an approval or a rejection. */
export function sendDecision(target: DecisionTarget, run: string, exec: Exec): Promise<SendResult> {
  return sendMessage(target.session, buildDecisionMessage(target), run, exec);
}

/**
 * Runs `hub send` and maps the result with `readSendResult`. A throw
 * from `exec` reads as `unsure`, since the send may have started.
 */
async function sendMessage(session: string, message: string, run: string, exec: Exec): Promise<SendResult> {
  try {
    const result = await exec("hub", ["send", session, message, "--run", run], { timeout: SEND_TIMEOUT_MS });
    return readSendResult(result.code, result.stdout, result.stderr, result.killed);
  } catch (error) {
    return readSendResult(1, "", String(error), false);
  }
}
