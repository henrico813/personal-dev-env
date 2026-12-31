import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { registerProcessTitle } from "./process-title.ts";

/** A stand-in for Pi's extension API that keeps each handler `on` registers, by event name. */
function makeFakePi() {
  const handlers = new Map();
  return { handlers, on: (name, handler) => handlers.set(name, handler) };
}

describe("registerProcessTitle", () => {
  /** Herdr misses a hub whose process is not named pi at start, so the rename must wait for the first prompt. */
  test("renames to regent only after the first prompt", () => {
    const pi = makeFakePi();
    const proc = { title: "pi" };

    registerProcessTitle(pi, proc);
    const titleAtLoad = proc.title;
    pi.handlers.get("before_agent_start")();

    assert.equal(titleAtLoad, "pi");
    assert.equal(proc.title, "regent");
  });
});
