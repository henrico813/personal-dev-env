import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { readSettings } from "../../chezmoi/dot_config/opencode/pde-usage/quota/settings.js";
import {
  askClaudeUsage,
  readClaudeStatusWindows,
  readClaudeUsage,
} from "../../chezmoi/dot_config/opencode/pde-usage/quota/claude.js";
import { askCodexLimits, readCodexQuota } from "../../chezmoi/dot_config/opencode/pde-usage/quota/codex.js";
import { askCopilotUser, readCopilotQuota } from "../../chezmoi/dot_config/opencode/pde-usage/quota/copilot.js";
import { describePlanLines } from "../../chezmoi/dot_config/opencode/pde-usage/quota/lines.js";
import { makeFakeTools } from "./quota-fakes.mjs";

/** Claude Code's `get_usage` reply recorded on this machine, trimmed to what the reader uses. */
const usageReply = JSON.parse(readFileSync(new URL("samples/quota/claude-get-usage.json", import.meta.url), "utf8"));
/** A Codex `account/rateLimits/read` result in the recorded shape, with made-up numbers. */
const codexAnswer = JSON.parse(readFileSync(new URL("samples/quota/codex-rate-limits.json", import.meta.url), "utf8"));
/** A `/copilot_internal/user` answer in the recorded shape with no premium quota, with made-up numbers. */
const copilotAnswer = JSON.parse(readFileSync(new URL("samples/quota/copilot-user.json", import.meta.url), "utf8"));
/** The sample's weekly reset, `2026-11-18 02:00` UTC. */
const WEEK_END = Date.UTC(2026, 10, 18, 2, 0);

describe("readClaudeUsage", () => {
  /**
   * The `weekly_all` row is the total across models the user asked for, and
   * a model's own row must keep its name, or the two would show as one.
   */
  test("takes weekly total", () => {
    assert.deepEqual(readClaudeUsage(usageReply), {
      ok: true,
      windows: [
        { name: "weekly", usedPercent: 48, resetsAt: WEEK_END },
        { name: "weekly Fable", usedPercent: 0, resetsAt: WEEK_END },
      ],
    });
  });

  /** The request is experimental, so a reply without `limits[]` must still give the weekly number. */
  test("falls back to windows", () => {
    const { limits, ...named } = usageReply.rate_limits;

    assert.deepEqual(readClaudeUsage({ ...usageReply, rate_limits: named }), {
      ok: true,
      windows: [{ name: "weekly", usedPercent: 48, resetsAt: WEEK_END }],
    });
  });

  /** Each case is a name, the reply and the code expected. */
  const unusableCases = [
    ["no subscription", { ...usageReply, subscription_type: null, rate_limits_available: false, rate_limits: null }, "no-plan"],
    ["rate limits null", { ...usageReply, rate_limits: null }, "empty-answer"],
    ["unknown shape", { usage: "48%" }, "bad-answer"],
  ];
  for (const [name, reply, code] of unusableCases) {
    /**
     * `no-plan` hides Claude, while the other codes show `check failed`. A
     * wrong code hides a plan the user has or reports one they do not.
     */
    test(`codes unusable replies, ${name}`, () => {
      assert.deepEqual(readClaudeUsage(reply), { ok: false, code });
    });
  }
});

describe("readClaudeStatusWindows", () => {
  /**
   * The status line's reset times are in seconds while the store's are in
   * milliseconds, and the store must never hold a Claude dollar amount.
   */
  test("converts reset seconds, drops dollars", () => {
    const status = {
      cost: { total_cost_usd: 1.25 },
      rate_limits: {
        five_hour: { used_percentage: 12, resets_at: 1794578400 },
        seven_day: { used_percentage: 48, resets_at: 1794967200 },
        spend_limit: { used_usd: 3.5 },
      },
    };

    assert.deepEqual(readClaudeStatusWindows(status), [
      { name: "5-hour", usedPercent: 12, resetsAt: 1794578400000 },
      { name: "weekly", usedPercent: 48, resetsAt: 1794967200000 },
    ]);
  });
});

describe("askClaudeUsage", () => {
  /**
   * The answer must come from a run that skips the user's own settings, or
   * it has no numbers. Claude Code must have exited when the check returns,
   * or one leaked `claude` per check piles up over a day.
   */
  test("answers without user settings, then exits", async (t) => {
    const fake = makeFakeTools(t, usageReply);

    const result = await askClaudeUsage({ run: runWith(fake.env), cwd: makeEmptyDir(t), timeoutMs: 10_000 });

    assert.equal(result.ok, true);
    assert.deepEqual(result.windows[0], { name: "weekly", usedPercent: 48, resetsAt: WEEK_END });
    assert.throws(() => process.kill(Number(readFileSync(fake.pidFile, "utf8")), 0), { code: "ESRCH" });
  });

  /**
   * A Claude Code that never answers must give `timeout`, which shows
   * `check failed`, and must still be stopped, or each check leaves one behind.
   */
  // The timeout fails a run that never stops `claude`, before the fake exits by itself.
  test("times out and stops silent claude", { timeout: 10_000 }, async (t) => {
    const fake = makeFakeTools(t, usageReply, { claude: "hang" });

    const result = await askClaudeUsage({ run: runWith(fake.env), cwd: makeEmptyDir(t), timeoutMs: 500 });

    assert.deepEqual(result, { ok: false, code: "timeout" });
    assert.throws(() => process.kill(Number(readFileSync(fake.pidFile, "utf8")), 0), { code: "ESRCH" });
  });
});

describe("readCodexQuota", () => {
  /** Codex names its windows only by length and gives the reset in seconds, so a wrong name or unit misleads. */
  test("names windows by length, reset in ms", () => {
    const weekly = { usedPercent: 30, windowDurationMins: 10080, resetsAt: 1797500000 };

    assert.deepEqual(readCodexQuota({ rateLimits: { ...codexAnswer.rateLimits, secondary: weekly } }), {
      ok: true,
      windows: [
        { name: "monthly", usedPercent: 40, resetsAt: 1798000000000 },
        { name: "weekly", usedPercent: 30, resetsAt: 1797500000000 },
      ],
    });
  });
});

describe("askCodexLimits", () => {
  /** `no-login` hides Codex on a machine where nobody uses it, where `bad-answer` would show `check failed`. */
  test("codes missing login as no-login", async (t) => {
    const fake = makeFakeTools(t, usageReply);

    assert.deepEqual(await askCodexLimits({ run: runWith(fake.env), timeoutMs: 10_000 }), { ok: false, code: "no-login" });
  });

  /**
   * A Codex that never answers must give `timeout`, which shows `check
   * failed`, and must be stopped, or each check leaves one behind.
   */
  // The test timeout fails a run that never stops `codex` instead of hanging.
  test("times out and stops silent codex", { timeout: 10_000 }, async (t) => {
    const fake = makeFakeTools(t, usageReply, { codexReply: "hang" });

    const result = await askCodexLimits({ run: runWith(fake.env), timeoutMs: 500 });

    assert.deepEqual(result, { ok: false, code: "timeout" });
    assert.throws(() => process.kill(Number(readFileSync(fake.codexPidFile, "utf8")), 0), { code: "ESRCH" });
  });
});

describe("readCopilotQuota", () => {
  /**
   * GitHub gives the share left, and a free plan lists premium requests
   * with no entitlement, which would read as 100% used.
   */
  test("takes used share, skips absent quotas", () => {
    assert.deepEqual(readCopilotQuota(copilotAnswer), {
      ok: true,
      windows: [
        { name: "chat", usedPercent: 25, resetsAt: Date.UTC(2030, 0, 1) },
        { name: "completions", usedPercent: 10, resetsAt: Date.UTC(2030, 0, 1) },
      ],
    });
  });

  /** A paid plan holds premium requests, the quota that runs out first. */
  test("shows premium window when plan has it", () => {
    const premium_interactions = { ...copilotAnswer.quota_snapshots.premium_interactions, has_quota: true, entitlement: 300, percent_remaining: 40 };

    const check = readCopilotQuota({ ...copilotAnswer, quota_snapshots: { premium_interactions } });

    assert.deepEqual(check, { ok: true, windows: [{ name: "premium", usedPercent: 60, resetsAt: Date.UTC(2030, 0, 1) }] });
  });

  /** A plan with unlimited quotas, such as a business seat, must still show its line. */
  test("prints unlimited quotas as unlimited", () => {
    const unlimited = { has_quota: true, entitlement: 0, unlimited: true, percent_remaining: 100 };
    const answer = { ...copilotAnswer, quota_snapshots: { chat: unlimited, completions: unlimited, premium_interactions: unlimited } };

    const check = readCopilotQuota(answer);
    const lines = describePlanLines([{ provider: "copilot", checkedAt: 0, failed: null, windows: check.windows }], { now: 0 });

    assert.deepEqual(
      lines.map((line) => line.text),
      ["Copilot chat unlimited", "Copilot completions unlimited", "Copilot premium unlimited"],
    );
  });

  /** An account whose quotas are all absent has no plan to show, and `no-plan` hides its line. */
  test("codes only absent quotas as no-plan", () => {
    const { premium_interactions } = copilotAnswer.quota_snapshots;

    assert.deepEqual(readCopilotQuota({ ...copilotAnswer, quota_snapshots: { premium_interactions } }), { ok: false, code: "no-plan" });
  });
});

describe("askCopilotUser", () => {
  /** Each case is a name, the error and stdout gh gives, and the code expected. */
  const failureCases = [
    ["gh missing", Object.assign(new Error("spawn gh ENOENT"), { code: "ENOENT" }), "", "no-tool"],
    ["gh logged out", Object.assign(new Error("exit 4"), { code: 4 }), "", "no-login"],
    ["no Copilot", Object.assign(new Error("exit 1"), { code: 1 }), '{"message":"Not Found","status":"404"}', "no-plan"],
    ["proxy refused", Object.assign(new Error("exit 1"), { code: 1 }), "", "unreachable"],
    ["gh too slow", Object.assign(new Error("killed"), { killed: true, signal: "SIGTERM" }), "", "timeout"],
  ];
  for (const [name, error, stdout, code] of failureCases) {
    /**
     * The first three hide Copilot on a machine without it, and
     * `unreachable` and `timeout` start GitHub's 6-hour wait. A wrong code shows
     * `check failed` for a plan the user lacks, or asks a blocked network
     * every 5 minutes.
     */
    test(`codes failure, ${name}`, async () => {
      const run = (command, args, options, done) => done(error, stdout);

      assert.deepEqual(await askCopilotUser({ run }), { ok: false, code });
    });
  }
});

/** Returns a spawn that runs each tool with `env`, so the fakes come first on PATH. */
function runWith(env) {
  return (command, args, options) => spawn(command, args, { ...options, env });
}

/** Returns a new empty folder for Claude Code to run in, which the test deletes when it ends. */
function makeEmptyDir(t) {
  const dir = mkdtempSync(join(tmpdir(), "pde-quota-cwd-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

describe("readSettings", () => {
  /** Each case is a name, what `pde-installer setting get` does, and the setting expected. */
  const settingCases = [
    ["off is kept", () => "off\n", "off"],
    ["unknown value is on", () => "maybe\n", "on"],
    ["failed command is on", () => { throw new Error("unknown command"); }, "on"],
  ];
  for (const [name, run, expected] of settingCases) {
    /**
     * Turning the check off is how the user stops the call that skips their
     * Claude Code settings, and a pde-installer without the setting must
     * still check.
     */
    test(`reads quota_claude_usage_check, ${name}`, () => {
      assert.deepEqual(readSettings({ run }), { claudeUsageCheck: expected });
    });
  }
});
