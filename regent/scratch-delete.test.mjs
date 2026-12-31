import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { SCRATCH_DELETE_REFUSAL, findScratchDelete } from "./command-rules.js";
import { registerScratchDeleteRefusal } from "./scratch-delete.ts";

/** A stand-in for Pi's extension API that keeps each handler `on` registers, by event name. */
function makeFakePi() {
  const handlers = new Map();
  return { handlers, on: (name, handler) => handlers.set(name, handler) };
}

describe("findScratchDelete", () => {
  /** Each of these deletes other sessions' scratch folders; the first two did on 12-23 and 12-29. */
  test("refuses wildcard deletes of scratch folders", (t) => {
    const refused = {
      "first incident": "rm -rf /home/u/.local/state/pde-work.jbWqOf /home/u/.local/state/pde-work.*/ 2>/dev/null; true",
      "second incident": "rm -rf ~/.local/state/pde-work.*",
      "joined flags fr": "rm -fr ~/.local/state/*",
      "find delete": "find ~/.local/state -maxdepth 1 -name 'pde-q.*' -delete",
      "after cd": "cd ~/.local/state && rm -rf herdr-hub.*",
      "state folder itself": "rm -rf ~/.local/state/",
      "find piped to xargs rm": "find ~/.local/state -name 'pde-work.*' | xargs rm -rf",
      "find after timeout": "timeout 30 find ~/.local/state -name 'auto-run.*' -delete",
    };
    for (const [name, command] of Object.entries(refused)) {
      t.test(name, () => assert.equal(findScratchDelete(command), SCRATCH_DELETE_REFUSAL));
    }
  });

  /** A session must still be able to delete its own folder and the files in it. */
  test("passes deletes inside one folder", (t) => {
    const passed = {
      "own folder": "rm -rf ~/.local/state/pde-work.AbC123",
      "files in own folder": "rm -rf ~/.local/state/pde-work.AbC123/*",
    };
    for (const [name, command] of Object.entries(passed)) {
      t.test(name, () => assert.equal(findScratchDelete(command), null));
    }
  });

  /** Listing scratch folders by wildcard is how a session finds its own. */
  test("passes a wildcard listing", () => {
    assert.equal(findScratchDelete("ls -d ~/.local/state/pde-work.*"), null);
  });
});

describe("registerScratchDeleteRefusal", () => {
  /** The `tool_call` handler is the only code in regent that blocks the delete before it runs. */
  test("blocks a bash scratch delete", () => {
    const pi = makeFakePi();
    registerScratchDeleteRefusal(pi);

    const call = { type: "tool_call", toolName: "bash", toolCallId: "call-1", input: { command: "rm -rf ~/.local/state/pde-work.*" } };
    const result = pi.handlers.get("tool_call")(call);

    assert.deepEqual(result, { block: true, reason: SCRATCH_DELETE_REFUSAL });
  });
});
