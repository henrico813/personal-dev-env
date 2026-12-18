import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { setHubCommandTimeout } from "./hub-timeout.ts";

describe("setHubCommandTimeout", () => {
  /**
   * A `hub ` call the model gave no `timeout` must get 300 seconds, or the
   * bridge cuts `hub handoff` off at 120. A `timeout` the model chose stays.
   */
  test("gives 300 only to untimed hub calls", () => {
    const cases = [
      { name: "hub call", command: "hub handoff", timeout: undefined, expected: 300 },
      { name: "timeout given", command: "hub handoff", timeout: 30, expected: 30 },
    ];

    for (const { name, command, timeout, expected } of cases) {
      const input = timeout === undefined ? { command } : { command, timeout };
      setHubCommandTimeout(input);
      assert.equal(input.timeout, expected, name);
    }
  });
});
