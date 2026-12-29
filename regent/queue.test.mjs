import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { drawQueue, readQueue } from "./queue.ts";

/** A run that printed `value` as JSON and exited 0. */
const makeJsonRun = (value) => ({ stdout: JSON.stringify(value), stderr: "", code: 0, killed: false });

/** A run that failed with `stderr` and exit 1. */
const makeFailedRun = (stderr) => ({ stdout: "", stderr, code: 1, killed: false });

/** Two requests, one waiting on the user and one already run. */
const REQUESTS = makeJsonRun({
  problems: [],
  requests: [
    { ref: "A1c57b6", summary: "merge #358, owner/demo", state: "pending" },
    { ref: "A4e72dc", summary: "Tracker: close issue #12, PROJ project", state: "ran" },
  ],
});

/** Two in-review cards, one with two `next:` notes and one with none. */
const CARDS = {
  "list --stage in-review --json": makeJsonRun([{ key: "DEMO-12" }, { key: "DEMO-14" }]),
  "show DEMO-12 --json": makeJsonRun({
    sections: {
      Log: "- 2026-11-10 note (hub): next: read plan DEMO-11\n- 2026-11-11 in-review: by hub\n- 2026-11-11 note (hub): next: review PR #498",
    },
  }),
  "show DEMO-14 --json": makeJsonRun({ sections: { Log: "- 2026-11-12 in-review: by hub" } }),
};

/** An exec that answers `hub requests` with `requests` and `card` from `CARDS`. */
const makeExec = (requests) => async (command, args) => (command === "hub" ? requests : CARDS[args.join(" ")]);

/** Cuts ASCII text to `width` columns with `~` in the last one, as pi-tui does. */
const cutAscii = (text, width) => (text.length <= width ? text : `${text.slice(0, width - 1)}~`);

describe("readQueue", () => {
  /**
   * The user must see only approvals still waiting, and each review
   * card's newest step. The caller's wait lines must end the list, in
   * the order given.
   */
  test("lists pending approvals, newest next steps, waits", async () => {
    const lines = await readQueue(makeExec(REQUESTS), ["questions: 3 (/ql)", "tabs: 1", "  docs-fix blocked"]);

    assert.deepEqual(lines, [
      "approvals: 1",
      "  A1c57b6 merge #358, owner/demo",
      "in review: 2",
      "  DEMO-12 review PR #498",
      "  DEMO-14 no next step",
      "questions: 3 (/ql)",
      "tabs: 1",
      "  docs-fix blocked",
    ]);
  });

  /** One failed read must not hide the rest of the queue. */
  test("keeps other parts when requests fail", async () => {
    const lines = await readQueue(makeExec(makeFailedRun("hub: no run folder\n")), ["questions: 3 (/ql)"]);

    assert.deepEqual(lines, [
      "approvals not read: no run folder",
      "in review: 2",
      "  DEMO-12 review PR #498",
      "  DEMO-14 no next step",
      "questions: 3 (/ql)",
    ]);
  });
});

describe("drawQueue", () => {
  /** The user reads the hub on a 40-column phone, where a wrapped line breaks the list. */
  test("cuts lines to 40 columns", () => {
    const long = "  DEMO-12 review PR #498 and then try the new screen";

    const lines = drawQueue([long, "approvals: 1"], 80, cutAscii);

    assert.deepEqual(lines, ["  DEMO-12 review PR #498 and then try t~", "approvals: 1"]);
  });
});
