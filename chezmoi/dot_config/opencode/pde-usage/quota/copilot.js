// Reads Copilot plan usage from GitHub with the gh login. GitHub does not
// document `/copilot_internal/user`, so its answer may change. Start with
// askCopilotUser.
import { execFile } from "node:child_process";

// Copilot names each quota by an ID, and only the premium one needs a new name.
const QUOTA_NAMES = { premium_interactions: "premium" };
// gh exits with 4 when it has no login.
const GH_NO_LOGIN_EXIT = 4;

/**
 * Asks `gh api /copilot_internal/user` and returns the check. It never
 * rejects. GitHub's own error answers, such as 404 for an account without
 * Copilot, come on stdout with gh's exit code 1.
 */
export async function askCopilotUser({ run = execFile, timeoutMs = 15_000 } = {}) {
  return new Promise((resolve) => {
    run("gh", ["api", "/copilot_internal/user"], { timeout: timeoutMs }, (error, stdout) => {
      if (error?.code === "ENOENT") return resolve({ ok: false, code: "no-tool" });
      if (error?.killed) return resolve({ ok: false, code: "timeout" });
      if (error?.code === GH_NO_LOGIN_EXIT) return resolve({ ok: false, code: "no-login" });
      const answer = parseJson(stdout);
      if (error) return resolve(readGitHubError(answer));
      resolve(answer === undefined ? { ok: false, code: "bad-answer" } : readCopilotQuota(answer));
    });
  });
}

/**
 * Returns the check from a `/copilot_internal/user` answer. GitHub gives the
 * share left, so the window holds 100 minus it. An unlimited quota gets an
 * `unlimited` window. A quota the plan does not have, with `entitlement` 0
 * or `has_quota` false, is skipped, since it would read 100% used. An
 * answer with none left is `no-plan`.
 */
export function readCopilotQuota(user) {
  const snapshots = user?.quota_snapshots;
  if (typeof snapshots !== "object" || snapshots === null) return { ok: false, code: "bad-answer" };
  const resetTime = Date.parse(user.quota_reset_date_utc);
  const resetsAt = Number.isNaN(resetTime) ? null : resetTime;
  const entries = Object.entries(snapshots);
  const unlimited = entries.filter(([, snapshot]) => snapshot?.unlimited === true);
  const held = entries.filter(
    ([, snapshot]) => !snapshot?.unlimited && snapshot?.has_quota !== false && snapshot?.entitlement > 0,
  );
  if (held.length === 0 && unlimited.length === 0) return { ok: false, code: "no-plan" };
  // A quota the plan has with no share left means GitHub changed its answer.
  if (held.some(([, snapshot]) => typeof snapshot.percent_remaining !== "number")) return { ok: false, code: "bad-answer" };
  const windows = entries.flatMap(([id, snapshot]) => {
    const name = QUOTA_NAMES[id] ?? id;
    if (snapshot?.unlimited === true) return [{ name, usedPercent: 0, resetsAt: null, unlimited: true }];
    if (!held.some(([heldId]) => heldId === id)) return [];
    return [{ name, usedPercent: 100 - snapshot.percent_remaining, resetsAt }];
  });
  return { ok: true, windows };
}

/**
 * Returns the check for a failed gh call from GitHub's JSON answer. With no
 * JSON, gh never reached GitHub, so the network or a proxy refused it.
 */
function readGitHubError(answer) {
  if (answer === undefined) return { ok: false, code: "unreachable" };
  if (answer.status === "404") return { ok: false, code: "no-plan" };
  if (answer.status === "401") return { ok: false, code: "no-login" };
  return { ok: false, code: "bad-answer" };
}

/** Returns the parsed JSON object in `text`, or undefined. */
function parseJson(text) {
  try {
    const value = JSON.parse(text);
    return typeof value === "object" && value !== null ? value : undefined;
  } catch {
    return undefined;
  }
}
