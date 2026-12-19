import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import plugin from "../../chezmoi/dot_config/opencode/plugins/pde-secret-redaction.js";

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
