// Fake provider tools for the quota tests, so no test starts the real
// `claude`, `gh`, `codex` or `pde-installer`. Each fake is put first on PATH.
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

/**
 * Returns a folder of fake tools and an environment with it first on PATH.
 * With `claude` set to `answer`, the fake `claude` answers `get_usage` with
 * `reply` and then stays up while its input is open, as the real one does.
 * It answers with `rate_limits` null unless given `--setting-sources
 * project`, as the real one does under the user's "no non-essential traffic"
 * setting. With `hang` it never answers, and with `missing` there is no
 * `claude` and PATH holds only the folder. The fake writes its process ID to
 * `pidFile`. The fake `pde-installer` turns the Antigravity check off, so no
 * test asks a real `agy`, unless `antigravity` is `on`, which also adds a
 * fake Antigravity app but no `agy`. It knows no other setting. The fake `gh`
 * answers `/copilot_internal/user` with `ghReply`, and the fake `codex`
 * answers `account/rateLimits/read` with `codexReply`; without a reply each
 * answers as a tool with no login. With `codexReply` set to `hang`, the fake
 * `codex` never answers rate limits. It writes its process ID to
 * `codexPidFile`. The test deletes the folder when it ends.
 */
export function makeFakeTools(t, reply, { claude: mode = "answer", ghReply, codexReply, antigravity = "off" } = {}) {
  const binDir = mkdtempSync(join(tmpdir(), "pde-quota-bin-"));
  t.after(() => rmSync(binDir, { recursive: true, force: true }));
  const pidFile = join(binDir, "claude.pid");
  const claude = `#!/usr/bin/env node
const { writeFileSync } = require("node:fs");
writeFileSync(${JSON.stringify(pidFile)}, String(process.pid));
const reply = ${JSON.stringify(reply)};
const skipsUserSettings = process.argv.join(" ").includes("--setting-sources project");
// A fake that nobody stops exits by itself, so a broken test fails instead of hanging.
setTimeout(() => process.exit(1), 20_000);
process.stdout.write(JSON.stringify({ type: "system", subtype: "init" }) + "\\n");
let pending = "";
process.stdin.on("data", (chunk) => {
  if (${JSON.stringify(mode === "hang")}) return;
  pending += chunk;
  if (!pending.includes("\\n")) return;
  const request = JSON.parse(pending.split("\\n")[0]);
  const usage = skipsUserSettings ? reply : { ...reply, rate_limits: null };
  const response = { subtype: "success", request_id: request.request_id, response: usage };
  process.stdout.write(JSON.stringify({ type: "control_response", response }) + "\\n");
});
`;
  if (mode !== "missing") writeFileSync(join(binDir, "claude"), claude, { mode: 0o755 });
  writeFileSync(join(binDir, "gh"), makeFakeGh(ghReply), { mode: 0o755 });
  const codexPidFile = join(binDir, "codex.pid");
  writeFileSync(join(binDir, "codex"), makeFakeCodex(codexReply, codexPidFile), { mode: 0o755 });
  const antigravityOff = antigravity === "on" ? "" : '[ "$3" = quota_antigravity_usage_check ] && echo off && exit 0\n';
  writeFileSync(join(binDir, "pde-installer"), `#!/bin/sh\n${antigravityOff}exit 1\n`, { mode: 0o755 });
  if (antigravity === "on") writeFileSync(join(binDir, "antigravity"), "#!/bin/sh\nexit 0\n", { mode: 0o755 });
  // The real tools may sit beside node on PATH, so a missing fake leaves PATH with nothing else.
  const path = mode === "missing" ? binDir : `${binDir}${delimiter}${process.env.PATH}`;
  return { binDir, pidFile, codexPidFile, env: { ...process.env, PATH: path } };
}

// The fake `gh` and `codex` use only shell builtins, so they run when PATH holds nothing else.

/** Returns a fake `gh` that prints `reply`, or exits 4 as gh does with no login. */
function makeFakeGh(reply) {
  if (reply === undefined) return "#!/bin/sh\necho 'To get started with GitHub CLI, please run:  gh auth login' >&2\nexit 4\n";
  return `#!/bin/sh\nprintf '%s' ${quoteShell(JSON.stringify(reply))}\n`;
}

/**
 * Returns a fake `codex app-server` that writes its process ID to `pidFile`
 * and answers `initialize`, then `account/rateLimits/read` with `reply`, or
 * with Codex's no-login error. With `reply` set to `hang` it never answers
 * rate limits.
 */
function makeFakeCodex(reply, pidFile) {
  const answer = reply === undefined
    ? { id: 2, error: { code: -32600, message: "codex account authentication required to read rate limits" } }
    : { id: 2, result: reply };
  const rateLimitsLine = reply === "hang" ? ":" : `printf '%s\\n' ${quoteShell(JSON.stringify(answer))}`;
  return `#!/bin/sh
echo $$ > ${quoteShell(pidFile)}
while read -r line; do
  case "$line" in
    *'"id":1,'*) echo '{"id":1,"result":{}}' ;;
    *'"id":2,'*) ${rateLimitsLine} ;;
  esac
done
`;
}

/** Returns `text` as one single-quoted shell word. */
function quoteShell(text) {
  return `'${text.replaceAll("'", "'\\''")}'`;
}
