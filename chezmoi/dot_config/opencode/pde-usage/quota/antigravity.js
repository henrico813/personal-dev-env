// Reads Antigravity plan usage from `agy usage --json`. It prints one row per
// quota limit, with a model group, a five-hour or weekly window, the share
// left and the reset time. Antigravity's docs name no JSON fields, so the
// reader takes the field names Antigravity's app uses for a model's quota,
// `remainingFraction` and `resetTime`, and a few likely others.
import { execFile } from "node:child_process";
import { existsSync } from "node:fs";
import { delimiter, join } from "node:path";

// The keys a reply may keep its rows under, when it is not a list itself.
const ROW_LISTS = ["quotas", "limits", "rows", "usage"];
// `agy usage` fails this way without a signed-in account, or with a Gemini API key.
const SIGNED_OUT = /sign(ed)? ?in|log ?in|auth|api key/i;

/**
 * Runs `agy usage --json` once and returns the check. Without `agy`, the
 * check is `no-login` when the Antigravity app is on PATH, since the user
 * has the plan but no signed-in `agy`, and `no-tool` otherwise. `command`
 * is the path of `agy`, which tests replace.
 */
export function askAntigravityUsage({ command = "agy", timeoutMs = 30_000, path = process.env.PATH ?? "" } = {}) {
  return new Promise((resolve) => {
    const child = execFile(command, ["usage", "--json"], { timeout: timeoutMs, encoding: "utf8" }, (error, stdout, stderr) => {
      if (!error) return resolve(readAntigravityUsage(parseJson(stdout)));
      if (error.code === "ENOENT") return resolve({ ok: false, code: isOnPath("antigravity", path) ? "no-login" : "no-tool" });
      // execFile kills `agy` at the timeout.
      if (error.killed) return resolve({ ok: false, code: "timeout" });
      resolve({ ok: false, code: SIGNED_OUT.test(`${stderr}${stdout}`) ? "no-login" : "bad-answer" });
    });
    // A closed input makes an `agy` that would prompt for a login fail at once.
    child.stdin?.end();
  });
}

/**
 * Returns the check from `agy usage --json`. Each row becomes a window named
 * by its model group's first word and its window, such as `Gemini weekly`.
 * A row given as a count left of a total counts too.
 */
export function readAntigravityUsage(reply) {
  const rows = Array.isArray(reply) ? reply : ROW_LISTS.map((key) => reply?.[key]).find(Array.isArray);
  if (!rows) return { ok: false, code: "bad-answer" };
  const windows = rows.flatMap(readRow);
  return windows.length === 0 ? { ok: false, code: "empty-answer" } : { ok: true, windows };
}

/** Returns the row's window in a list, or none when the row lacks a group, window or share left. */
function readRow(row) {
  const leftPercent = readLeftPercent(row);
  const group = findText(row?.modelGroup, row?.group, row?.label);
  const window = findText(row?.window, row?.period, row?.limit);
  if (leftPercent === null || !group || !window) return [];
  const name = `${group.split(" ")[0]} ${nameWindow(window)}`;
  return [{ name, usedPercent: 100 - leftPercent, resetsAt: parseTime(row.resetTime ?? row.resetsAt) }];
}

/** Returns the share left as a percent, or null when the row gives none. */
function readLeftPercent(row) {
  if (typeof row?.remainingFraction === "number") return row.remainingFraction * 100;
  if (typeof row?.remainingPercent === "number") return row.remainingPercent;
  if (typeof row?.remaining === "number" && typeof row?.total === "number" && row.total > 0) return (row.remaining / row.total) * 100;
  return null;
}

/** Returns `weekly` or `5-hour` for the two documented windows, else the text itself. */
function nameWindow(text) {
  if (/week/i.test(text)) return "weekly";
  if (/^5\s*h|five/i.test(text)) return "5-hour";
  return text;
}

/** Returns whether a program of this name is in one of PATH's folders. */
function isOnPath(name, path) {
  return path.split(delimiter).some((dir) => dir !== "" && existsSync(join(dir, name)));
}

/** Returns the first argument that is a non-empty string, or undefined. */
function findText(...values) {
  return values.find((value) => typeof value === "string" && value !== "");
}

/** Returns epoch milliseconds from an ISO time or epoch seconds, or null. */
function parseTime(value) {
  if (typeof value === "number") return value < 1e12 ? value * 1000 : value;
  const time = typeof value === "string" ? Date.parse(value) : Number.NaN;
  return Number.isNaN(time) ? null : time;
}

/** Returns parsed JSON, or undefined when the text is not JSON. */
function parseJson(text) {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}
