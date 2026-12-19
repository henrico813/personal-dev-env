import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { findRefusedCommand, maskToolResult, registerSecretMasking } from "./secret-masking.ts";

/** Cases shared with the OpenCode plugin's test, so both programs mask the same text. */
const SAMPLES = JSON.parse(readFileSync(new URL("./testdata/secret-samples.json", import.meta.url), "utf8"));

/** A made-up `.env` line, built from pieces as the sample file's are. */
const ENV_LINE = "DEMO_TOKEN=" + "fake-token-" + "0123456789";

/** The refusal the model reads in place of a decrypt command's output. */
const REFUSAL = "refused: this prints secrets; use pde-sops-peek FILE [KEY.PATH]";

/** A finished `cat .env` bash call whose output is `text`, as Pi passes it to `tool_result`. */
function makeBashResult(text, { isError = false, details = undefined } = {}) {
  return {
    type: "tool_result",
    toolName: "bash",
    toolCallId: "call-1",
    input: { command: "cat .env" },
    content: [{ type: "text", text }],
    isError,
    details,
  };
}

/** The text of the first content part after masking. */
const maskOutput = (event) => maskToolResult(event).content[0].text;

/** A stand-in for Pi's extension API that keeps each handler `on` registers, by event name. */
function makeFakePi() {
  const handlers = new Map();
  return { handlers, on: (name, handler) => handlers.set(name, handler) };
}

/** A `tool_call` event for `toolName` with `input`, as Pi passes it before the tool runs. */
const makeToolCall = (toolName, input) => ({ type: "tool_call", toolName, toolCallId: "call-2", input });

describe("registerSecretMasking", () => {
  /** These two handlers are the only code that turns masking and refusal on, so a wrong event name or result field leaks secrets. */
  test("registerSecretMasking turns on masking and refusal", () => {
    const pi = makeFakePi();
    registerSecretMasking(pi);

    const masked = pi.handlers.get("tool_result")(makeBashResult(ENV_LINE));
    const decrypt = pi.handlers.get("tool_call")(makeToolCall("bash", { command: "sops -d demo.enc" }));
    const read = pi.handlers.get("tool_call")(makeToolCall("read", { path: ".env" }));

    assert.equal(masked.content[0].text, "DEMO_TOKEN=[redacted]");
    assert.deepEqual(decrypt, { block: true, reason: REFUSAL });
    assert.equal(read, undefined);
  });
});

describe("maskToolResult", () => {
  /** A value the OpenCode plugin hides must be hidden in a regent hub too. */
  test("maskToolResult masks shared secret samples", async (t) => {
    for (const { name, pieces, expected } of SAMPLES.masked) {
      await t.test(name, () => assert.equal(maskOutput(makeBashResult(pieces.join(""))), expected.join("")));
    }
  });

  /** An agent edits by matching text it read, so code must come back unchanged. */
  test("maskToolResult keeps shared code samples", async (t) => {
    for (const { name, text } of SAMPLES.kept) {
      await t.test(name, () => assert.equal(maskOutput(makeBashResult(text)), text));
    }
  });

  /** Unlike OpenCode's, a Pi error result can hold command output, so it is masked too. */
  test("maskToolResult masks error text", () => {
    const event = makeBashResult(`exit code 1\n${ENV_LINE}`, { isError: true });

    assert.equal(maskOutput(event), "exit code 1\nDEMO_TOKEN=[redacted]");
  });

  /** Pi saves `details` in the session file, so a secret left there stays on disk. */
  test("maskToolResult masks strings in details", () => {
    const event = makeBashResult("ok", { details: { notes: [ENV_LINE], lineCount: 3 } });

    assert.deepEqual(maskToolResult(event).details, { notes: ["DEMO_TOKEN=[redacted]"], lineCount: 3 });
  });

  /** Details text that starts with `data:`, such as a YAML file, is saved too, and check-sessions counts with the same walk. */
  test("maskToolResult masks data: text in details", () => {
    const event = makeBashResult("ok", { details: { file: `data:\n  ${ENV_LINE}` } });

    assert.deepEqual(maskToolResult(event).details, { file: "data:\n  DEMO_TOKEN=[redacted]" });
  });

  /** Masking an image's base64 bytes would break the image a tool returned. */
  test("maskToolResult keeps image data URLs in details", () => {
    const image = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAE=";

    assert.deepEqual(maskToolResult(makeBashResult("ok", { details: { image } })).details, { image });
  });

  /** Pi's tools return raw file text, so a YAML file whose first line is `data:` must still be masked. */
  test("maskToolResult masks data: text parts", () => {
    const event = makeBashResult(`data:\n  ${ENV_LINE}`);

    assert.equal(maskOutput(event), "data:\n  DEMO_TOKEN=[redacted]");
  });

  /** Pi sends images as image parts, so masking must not change their bytes while it still masks the text beside them. */
  test("maskToolResult keeps images, masks text", () => {
    const image = { type: "image", data: "iVBORw0KGgo=", mimeType: "image/png" };
    const event = { ...makeBashResult(ENV_LINE), content: [image, { type: "text", text: ENV_LINE }] };

    const { content } = maskToolResult(event);

    assert.deepEqual(content, [image, { type: "text", text: "DEMO_TOKEN=[redacted]" }]);
  });

  /** Pi keeps the unmasked result when a handler throws, so a failed walk must hide the whole result. */
  test("maskToolResult redacts everything on throw", () => {
    const details = { notes: [ENV_LINE] };
    details.self = details;

    const result = maskToolResult(makeBashResult(ENV_LINE, { details }));

    assert.deepEqual(result, { content: [{ type: "text", text: "[redacted]" }], details: {} });
  });

  /** A value that ran past the next `=` would make each key of a long log line rescan the rest of it, so a hub would stall on log output. */
  test("maskToolResult masks a long log line quickly", () => {
    const text = "level=info user=demo ".repeat(5_000) + "api_key=" + "fake-large-" + "0123456789";

    const started = performance.now();
    const output = maskOutput(makeBashResult(text));
    const elapsed = performance.now() - started;

    assert.ok(output.endsWith("api_key=[redacted]"));
    assert.ok(elapsed < 1_000, `masking took ${elapsed.toFixed(1)} ms`);
  });
});

describe("findRefusedCommand", () => {
  /** Each OpenCode deny pattern must stop a Pi hub too, wherever it sits in a longer command. */
  test("findRefusedCommand refuses each decrypt form", async (t) => {
    const cases = [
      ["short flag", "sops -d demo.enc"],
      ["no file", "sops -d"],
      ["flag after file", "sops demo.enc -d"],
      ["long flag", "sops --decrypt demo.enc"],
      ["exec-env", "sops exec-env demo.env 'printenv DEMO_TOKEN'"],
      ["after cd", "cd secrets && sops -d demo.enc | head"],
      ["later line", "echo ok\nsops -d demo.enc"],
      ["joined flags, d first", "sops -di demo.enc"],
      ["joined flags, d last", "sops -id demo.enc"],
    ];
    for (const [name, command] of cases) {
      await t.test(name, () => assert.equal(findRefusedCommand(command), REFUSAL));
    }
  });

  /** The refusal points to `pde-sops-peek`, so refusing it, `sops -e` or every sops call leaves the hub stuck. */
  test("findRefusedCommand allows other sops commands", () => {
    assert.equal(findRefusedCommand("sops --version"), null);
    assert.equal(findRefusedCommand("pde-sops-peek demo.enc"), null);
    assert.equal(findRefusedCommand("sops -e --indent 2 -i app.yaml"), null);
  });
});
