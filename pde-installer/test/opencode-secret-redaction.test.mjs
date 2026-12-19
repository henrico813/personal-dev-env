import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test, { after } from "node:test";

const CHEZMOI = fileURLToPath(new URL("../../chezmoi", import.meta.url));

// Lays out the plugin and its rules file as `chezmoi apply` installs them, so
// the test fails when the template or the plugin's import path is wrong.
// Needs chezmoi on PATH.
function installPlugin(home) {
  const opencode = join(home, "opencode");
  mkdirSync(join(opencode, "plugins"), { recursive: true });
  const template = readFileSync(join(CHEZMOI, "dot_config/opencode/pde-secret-rules.js.tmpl"));
  const rules = execFileSync("chezmoi", ["execute-template", "--source", CHEZMOI, "--config", join(home, "none.toml")], { input: template });
  writeFileSync(join(opencode, "pde-secret-rules.js"), rules);
  const plugin = join(opencode, "plugins", "pde-secret-redaction.js");
  copyFileSync(join(CHEZMOI, "dot_config/opencode/plugins/pde-secret-redaction.js"), plugin);
  return plugin;
}

const home = mkdtempSync(join(tmpdir(), "opencode-secret-redaction-"));
after(() => rmSync(home, { recursive: true, force: true }));
const { default: plugin } = await import(installPlugin(home));

// Runs a loaded plugin's hook on one finished shell result and returns the
// content part OpenCode would save and send to the model.
async function runShellHook(loaded, text) {
  let hook;
  await loaded.setup({
    tool: {
      hook: async (name, callback) => {
        assert.equal(name, "execute.after");
        hook = callback;
      },
    },
  });
  const event = { tool: "shell", status: "completed", result: { content: [{ type: "text", text }] } };
  await hook(event);
  return event.result.content[0];
}

// Runs a loaded plugin's hook on a shell result shaped as OpenCode sends it,
// and returns the result OpenCode would save.
async function runShellResult(loaded, text) {
  let hook;
  await loaded.setup({ tool: { hook: async (_name, callback) => (hook = callback) } });
  const event = {
    tool: "shell",
    status: "completed",
    result: {
      output: { exit: 0, truncated: false, output: text, status: "completed" },
      content: [{ type: "text", text }],
      metadata: { status: "completed", truncated: false, exit: 0 },
    },
  };
  await hook(event);
  return event.result;
}

// Returns the text of the installed plugin's result for one shell output.
async function redactShellOutput(text) {
  return (await runShellHook(plugin, text)).text;
}

// Cases shared with regent's masking test, so both programs mask the same text.
const SAMPLES = JSON.parse(readFileSync(new URL("../../regent/testdata/secret-samples.json", import.meta.url), "utf8"));

test("hides secret values in tool output", async (t) => {
  for (const { name, pieces, expected } of SAMPLES.masked) {
    await t.test(name, async () => {
      assert.equal(await redactShellOutput(pieces.join("")), expected.join(""));
    });
  }
});

// An agent edits by matching text it read, so code must come back unchanged.
test("keeps code, placeholders and paths", async (t) => {
  for (const { name, text } of SAMPLES.kept) {
    await t.test(name, async () => {
      assert.equal(await redactShellOutput(text), text);
    });
  }
});

// Masking an image's base64 bytes would break the image a tool returned.
test("keeps an image data URL", async () => {
  const image = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAE=";

  assert.equal(await redactShellOutput(image), image);
});

test("redacts large output within one second", async () => {
  const text = "plainwordtext".repeat(161_319) + " api_key: " + "fake-large-" + "0123456789";

  const started = performance.now();
  const output = await redactShellOutput(text);
  const elapsed = performance.now() - started;

  assert.ok(output.endsWith("api_key: [redacted]"));
  assert.ok(elapsed < 1_000, `redaction took ${elapsed.toFixed(1)} ms`);
});

// A value that ran past the next `=` would make each key of a long log line rescan the rest of it.
test("redacts a long log line within one second", async () => {
  const text = "level=info user=demo ".repeat(5_000) + "api_key=" + "fake-large-" + "0123456789";

  const started = performance.now();
  const output = await redactShellOutput(text);
  const elapsed = performance.now() - started;

  assert.ok(output.endsWith("api_key=[redacted]"));
  assert.ok(elapsed < 1_000, `redaction took ${elapsed.toFixed(1)} ms`);
});

// A missing rules file once made OpenCode drop the plugin and pass secrets through.
// A broken file must fail the same way, and keep the fields OpenCode needs to
// store the result, so the model sees the notice instead of "Tool result missing".
test("redaction plugin withholds output without working rules", async (t) => {
  const cases = [
    { name: "missing-file", rules: null },
    { name: "no-maskValue", rules: "export const MARK = 'x';\n" },
    { name: "maskValue-throws", rules: "export function maskValue() { throw new Error('bug'); }\n" },
  ];
  for (const { name, rules } of cases) {
    await t.test(name, async () => {
      const dir = join(home, name);
      mkdirSync(join(dir, "plugins"), { recursive: true });
      if (rules !== null) writeFileSync(join(dir, "pde-secret-rules.js"), rules);
      const path = join(dir, "plugins", "pde-secret-redaction.js");
      copyFileSync(join(CHEZMOI, "dot_config/opencode/plugins/pde-secret-redaction.js"), path);
      const { default: broken } = await import(path);
      const secret = "api_key=" + "fake-broken-" + "0123456789";

      const result = await runShellResult(broken, secret);

      assert.doesNotMatch(JSON.stringify(result), /fake-broken/);
      assert.match(result.content[0].text, /tool output withheld/);
      assert.equal(result.content[0].type, "text");
      assert.equal(result.metadata.status, "completed");
      assert.equal(result.output.exit, 0);
    });
  }
});
