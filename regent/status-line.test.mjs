import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, mock, test } from "node:test";
import { countUnreadReports, describeStatusLine, findLastNewsTime, findRunFolder, registerStatusLine } from "./status-line.ts";

/** A scratch run folder for the unread tests, removed after them. */
const RUN = mkdtempSync(join(tmpdir(), "regent-status-"));
after(() => rmSync(RUN, { recursive: true, force: true }));

describe("describeStatusLine", () => {
  /**
   * The phone's hub screen is 40 columns wide, and each case must still read
   * as the model, the time and the count; a long model name is cut first.
   */
  test("spells every state within 40 columns", () => {
    const newsAt = new Date(2026, 11, 20, 8, 54);
    const opus = { modelId: "claude-opus-5-5", thinkingLevel: "medium" };
    const longModel = { modelId: "openrouter/some-vendor-extra-long-model-name-20261201", thinkingLevel: "xhigh" };

    const rows = [
      describeStatusLine({ ...opus, newsAt, unread: 2 }),
      describeStatusLine({ ...opus, newsAt: null, unread: 0 }),
      describeStatusLine({ ...opus, newsAt, unread: null }),
      describeStatusLine({ modelId: undefined, thinkingLevel: undefined, newsAt, unread: 2 }),
      describeStatusLine({ ...longModel, newsAt: null, unread: 123 }),
    ];

    assert.deepEqual(rows, [
      "opus-5-5 med · 08:54 · 2 unread",
      "opus-5-5 med · no news · 0 unread",
      "opus-5-5 med · 08:54 · ? unread",
      "no model · 08:54 · 2 unread",
      "some-vendo~ xhigh · no news · 123 unread",
    ]);
    for (const row of rows) assert.ok(row.length <= 40, `wider than 40: ${row}`);
  });
});

describe("countUnreadReports", () => {
  /** A report that `hub read` archived must not count, or the count never drops after a read. */
  test("skips reports that hub read archived", async () => {
    for (const name of ["report-docs-fix.md", "report-demo-7-build.md", "report-docs-fix.20261220-0854.read", "notes.md"]) {
      writeFileSync(join(RUN, name), "");
    }

    const count = await countUnreadReports(RUN);

    assert.equal(count, 2);
  });

  /** A folder that cannot be listed must read as unknown, since 0 unread would hide waiting reports. */
  test("gives null for a missing folder", async () => {
    assert.equal(await countUnreadReports(join(RUN, "gone")), null);
  });
});

describe("findLastNewsTime", () => {
  /** The row's time must come from the newest news line, not an older one or another message. */
  test("takes the newest hub news entry", () => {
    const entries = [
      { type: "custom_message", customType: "hub-news", timestamp: "2026-12-20T07:10:00.000Z" },
      { type: "custom_message", customType: "hub-news", timestamp: "2026-12-20T07:54:00.000Z" },
      { type: "custom_message", customType: "regent-help", timestamp: "2026-12-20T08:00:00.000Z" },
      { type: "message", timestamp: "2026-12-20T08:01:00.000Z" },
    ];

    assert.deepEqual(findLastNewsTime(entries), new Date("2026-12-20T07:54:00.000Z"));
  });
});

describe("findRunFolder", () => {
  /** The kept `hub next` names the run the hub watches, which can differ from the pane's `HUB_RUN`. */
  test("uses hub next's run before HUB_RUN", () => {
    const other = "/srv/hub/herdr-hub.Zz99";

    assert.equal(findRunFolder('hub next --run "/srv/hub/herdr-hub.Ab12"', other), "/srv/hub/herdr-hub.Ab12");
    assert.equal(findRunFolder("hub next --run=/srv/hub/herdr-hub.Ab12", other), "/srv/hub/herdr-hub.Ab12");
    assert.equal(findRunFolder("hub next", other), other);
  });

  /** With no run named, the row must say the count is unknown rather than read some other folder. */
  test("gives null when no run is named", () => {
    assert.equal(findRunFolder(null, undefined), null);
    assert.equal(findRunFolder(null, ""), null);
  });
});

describe("registerStatusLine", () => {
  /** Waits until the fake ctx holds `count` rows, since each refresh lists a real folder first. */
  async function waitForRows(rows, count) {
    for (let turn = 0; turn < 1000 && rows.length < count; turn += 1) {
      await new Promise((resolve) => setImmediate(resolve));
    }
  }

  /**
   * The row must follow a new report and news line on its own, and a session
   * that ended must stop its timer, or every `/reload` would leave one running.
   */
  test("follows reports until session shutdown", async (t) => {
    // A run folder with no reports yet, named by the pane's HUB_RUN.
    const run = mkdtempSync(join(tmpdir(), "regent-status-run-"));
    const savedHubRun = process.env.HUB_RUN;
    process.env.HUB_RUN = run;
    t.after(() => {
      process.env.HUB_RUN = savedHubRun;
      rmSync(run, { recursive: true, force: true });
    });
    mock.timers.enable({ apis: ["setTimeout"] });
    t.after(() => mock.timers.reset());
    // A fake Pi and session whose rows land in `rows`.
    const handlers = new Map();
    const entries = [];
    const rows = [];
    registerStatusLine({ on: (name, handler) => handlers.set(name, handler) });
    const ctx = {
      hasUI: true,
      model: { id: "claude-opus-5-5" },
      thinkingLevel: "high",
      sessionManager: { getEntries: () => entries },
      ui: { setStatus: (_key, text) => rows.push(text) },
    };

    // The first row shows at session start.
    handlers.get("session_start")({ reason: "startup" }, ctx);
    await waitForRows(rows, 1);
    // A report and a news line show after one 5 s wait.
    writeFileSync(join(run, "report-docs-fix.md"), "");
    entries.push({ type: "custom_message", customType: "hub-news", timestamp: new Date(2026, 11, 20, 8, 54).toISOString() });
    mock.timers.tick(5_000);
    await waitForRows(rows, 2);
    // After shutdown, a new report changes nothing.
    handlers.get("session_shutdown")({ reason: "reload" }, ctx);
    writeFileSync(join(run, "report-demo-7-build.md"), "");
    mock.timers.tick(5_000);
    await waitForRows(rows, 3);

    assert.deepEqual(rows, ["opus-5-5 high · no news · 0 unread", "opus-5-5 high · 08:54 · 1 unread"]);
  });
});
