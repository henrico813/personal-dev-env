// Reads Codex plan usage from a short-lived `codex app-server`, with Codex's
// own login. Start with askCodexLimits.
import { spawn } from "node:child_process";

// Codex names a window only by its length in minutes.
const WINDOW_NAMES = { 300: "5-hour", 10080: "weekly", 43200: "monthly" };
// The server's error text when Codex has no login.
const NO_LOGIN_TEXT = /authentication required|not logged in/i;
// A stopped server that does not exit by then is killed.
const KILL_WAIT_MS = 2_000;

/**
 * Asks `account/rateLimits/read` and returns the check. The server speaks
 * JSON-RPC, one message per line, and wants `initialize` first. It is
 * stopped after the answer or the timeout, and the promise settles only
 * once it has exited. The promise never rejects.
 */
export async function askCodexLimits({ run = spawn, timeoutMs = 15_000 } = {}) {
  return new Promise((resolve) => {
    const child = run("codex", ["app-server"], { stdio: ["pipe", "pipe", "ignore"] });
    let result;
    let killTimer;
    const finish = (value) => {
      if (result) return;
      result = value;
      clearTimeout(timer);
      child.kill();
      killTimer = setTimeout(() => child.kill("SIGKILL"), KILL_WAIT_MS);
    };
    const timer = setTimeout(() => finish({ ok: false, code: "timeout" }), timeoutMs);
    const send = (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
    child.on("error", (error) => {
      finish({ ok: false, code: error.code === "ENOENT" ? "no-tool" : "bad-answer" });
      clearTimeout(killTimer);
      resolve(result);
    });
    // An exit before the answer means the server could not take the request.
    child.on("close", () => {
      finish({ ok: false, code: "bad-answer" });
      clearTimeout(killTimer);
      resolve(result);
    });
    // A server that exits early would otherwise end this process with EPIPE.
    child.stdin.on("error", () => {});
    let pending = "";
    // Text chunks keep a character split across two reads whole.
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      const lines = (pending + chunk).split("\n");
      pending = lines.pop();
      for (const line of lines) {
        const message = parseLine(line);
        if (message?.id === 1 && message.error) {
          finish({ ok: false, code: "bad-answer" });
        } else if (message?.id === 1) {
          send({ method: "initialized" });
          send({ id: 2, method: "account/rateLimits/read" });
        } else if (message?.id === 2) {
          finish(message.error ? readCodexError(message.error) : readCodexQuota(message.result));
        }
      }
    });
    send({ id: 1, method: "initialize", params: { clientInfo: { name: "pde-usage", version: "1" } } });
  });
}

/**
 * Returns the check from an `account/rateLimits/read` result. Each window
 * is named by its length, such as `monthly` for 43,200 minutes, and its
 * reset comes in epoch seconds.
 */
export function readCodexQuota(result) {
  const limits = result?.rateLimits;
  if (typeof limits !== "object" || limits === null) return { ok: false, code: "bad-answer" };
  const windows = [limits.primary, limits.secondary].flatMap((window) => {
    if (typeof window?.usedPercent !== "number") return [];
    const minutes = window.windowDurationMins;
    const resetsAt = typeof window.resetsAt === "number" ? window.resetsAt * 1000 : null;
    return [{ name: WINDOW_NAMES[minutes] ?? `${minutes}-minute`, usedPercent: window.usedPercent, resetsAt }];
  });
  return windows.length === 0 ? { ok: false, code: "empty-answer" } : { ok: true, windows };
}

/** Returns the check for a JSON-RPC error, `no-login` when Codex has no login. */
function readCodexError(error) {
  return { ok: false, code: NO_LOGIN_TEXT.test(error?.message ?? "") ? "no-login" : "bad-answer" };
}

/** Returns one parsed output line, or undefined when it is not JSON. */
function parseLine(line) {
  try {
    return JSON.parse(line);
  } catch {
    return undefined;
  }
}
