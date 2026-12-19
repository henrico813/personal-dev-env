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

// Runs the plugin's hook on one finished shell result and returns the text
// OpenCode would save and send to the model.
async function redactShellOutput(text) {
  let hook;
  await plugin.setup({
    tool: {
      hook: async (name, callback) => {
        assert.equal(name, "execute.after");
        hook = callback;
      },
    },
  });
  const event = { tool: "shell", status: "completed", result: { content: [{ type: "text", text }] } };
  await hook(event);
  return event.result.content[0].text;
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
