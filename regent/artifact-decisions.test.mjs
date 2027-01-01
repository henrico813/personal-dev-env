import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, test } from "node:test";
import { findDecisionFile, openDecisionStore } from "./artifact-decisions.ts";

/** A scratch folder for every test here, removed after them. */
const ROOT = mkdtempSync(join(tmpdir(), "regent-decisions-"));
after(() => rmSync(ROOT, { recursive: true, force: true }));

describe("openDecisionStore", () => {
  /**
   * Pi reloads after every regent install, so a decision kept only in
   * memory would bring every reviewed file back into the list. The
   * saved change time is what lets a rejected file come back once its
   * agent changes it.
   */
  test("keeps a decision after a reload", async () => {
    const note = join(ROOT, "DESIGN-Retry.md");
    const file = findDecisionFile(join(ROOT, "state"));
    const first = await openDecisionStore(file, () => 1_000);

    const failure = await first.record(note, "rejected", 500);
    const reloaded = await openDecisionStore(file);

    assert.equal(failure, null);
    assert.deepEqual(reloaded.find(note), { decision: "rejected", at: 1_000, modified: 500 });
  });

  /**
   * A file cut short or edited by hand must not stop `/artifacts` from
   * opening. The store starts empty, and the next decision replaces the
   * file with a good one.
   */
  test("replaces a broken file with good JSON", async () => {
    const file = join(ROOT, "broken.json");
    writeFileSync(file, '{"decisions": {');
    const store = await openDecisionStore(file);

    const failure = await store.record(join(ROOT, "DESIGN-Retry.md"), "approved", null);

    assert.equal(failure, null);
    assert.equal(JSON.parse(readFileSync(file, "utf8")).decisions[join(ROOT, "DESIGN-Retry.md")].decision, "approved");
  });

  /**
   * A decisions file that exists but cannot be read must never be
   * written over, or every earlier approval comes back into the list.
   * The decision is refused with a reason the screen shows.
   */
  test("keeps a file it cannot read", async () => {
    const file = join(ROOT, "unreadable");
    mkdirSync(file);
    const store = await openDecisionStore(file);

    const failure = await store.record(join(ROOT, "DESIGN-Retry.md"), "approved", null);

    assert.match(failure, /^cannot read the saved decisions/);
    assert.equal(statSync(file).isDirectory(), true);
  });

  /** Two hubs share one file; a write from one must not drop the other's decision. */
  test("keeps another store's decision on write", async () => {
    const file = findDecisionFile(mkdtempSync(join(ROOT, "two-")));
    const first = await openDecisionStore(file, () => 1_000);
    const second = await openDecisionStore(file, () => 2_000);

    await first.record("/vault/DEMO-13.md", "approved", null);
    await second.record("/vault/DEMO-12.md", "rejected", null);
    const restarted = await openDecisionStore(file);

    assert.equal(restarted.find("/vault/DEMO-13.md")?.decision, "approved");
    assert.equal(restarted.find("/vault/DEMO-12.md")?.decision, "rejected");
  });

  /** A hub must hide a file another hub approved, or the user may approve it twice. */
  test("reload shows another store's decision", async () => {
    const file = findDecisionFile(mkdtempSync(join(ROOT, "two-")));
    const first = await openDecisionStore(file);
    const second = await openDecisionStore(file);

    await first.record("/vault/DEMO-13.md", "approved", null);
    await second.reload();

    assert.equal(second.find("/vault/DEMO-13.md")?.decision, "approved");
  });
});
