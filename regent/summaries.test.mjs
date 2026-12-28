import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { summarizeCommand } from "./summaries.ts";

/** A hub run folder, as the hub agent passes it to `--run`. */
const RUN = "~/.local/state/herdr-hub.x";

describe("summarizeCommand", () => {
  /**
   * Each command the hub runs most reads as the words the user expects,
   * so a wrong pattern never shows a misleading tool line.
   */
  test("each sample command gives its tool line", () => {
    const samples = [
      [`hub send --run ${RUN} demo-118-build "go on"`, null, "sent to demo-118-build"],
      [
        `hub read --run ${RUN} demo-118-build`,
        "# Report from demo-118-build: #82 open\n\nBody.",
        "Report from demo-118-build: #82 open",
      ],
      [`hub report --run ${RUN} report.md`, null, "reported to the hub"],
      [
        `hub launch --run ${RUN} demo-118-build ~/h/20261203-x.md --model m`,
        null,
        "started a worker from 20261203-x.md",
      ],
      [
        'hub answer DEMO-102 Q1 "B"',
        "DEMO-102 Q1 answered 'Old logs: delete them?': B",
        "answered 'Old logs: delete them?' (DEMO-102): B",
      ],
      [
        'hub answer Q2 "A"',
        "Q2 (DEMO-102) Old logs: delete them? -> A: delete them each night",
        "answered 'Old logs: delete them?' (DEMO-102): A: delete them each night",
      ],
      ["hub ask DEMO-102 q.md", null, "asked a question on DEMO-102"],
      [`hub status --run ${RUN}`, null, "checked hub status"],
      [`hub next --run ${RUN}`, null, "waiting for news"],
      ["card show DEMO-118", null, "read card DEMO-118"],
      ["card move DEMO-118 in-review", null, "moved DEMO-118 to in-review"],
      ["gh pr view 82", null, "read PR #82"],
      ["pde-gh-write pr merge 82 --squash", null, "asked to merge #82"],
      ["cd ~/src/demo && git log --oneline -3", null, "git log --oneline -3"],
    ];

    for (const [command, output, expected] of samples) {
      assert.equal(summarizeCommand(command, output), expected, command);
    }
  });

  /**
   * Only the first command of a chain names the line, and a `&&` inside
   * quotes does not end it, so a message never reads as a second command.
   */
  test("chain shows only its first command", () => {
    assert.equal(summarizeCommand("jq .x file.json | head", null), "jq .x file.json");
    assert.equal(summarizeCommand('echo "a && b" | wc', null), 'echo "a && b"');
  });
});
