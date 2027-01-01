import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { ArtifactPanel, readKeyEvent } from "./artifact-panel.ts";

/** The phone's screen size. */
const PHONE = { columns: 40, rows: 16 };

/** One session with one plan file whose label is longer than a phone row. */
const SESSIONS = [
  {
    name: "retry-worker",
    card: "DEMO-12",
    artifacts: [{ kind: "plan", label: "DEMO-12 Retry uploads when the network drops", source: { kind: "file", path: "/vault/DEMO-12 Retry uploads.md" } }],
  },
];

/** Fake screen deps that list SESSIONS, load a two-line plan and record every send and decision. */
function makeDeps() {
  const sent = [];
  const decided = [];
  const marks = new Map();
  const deps = {
    readList: async (show) => {
      show({ list: { ok: true, sessions: SESSIONS }, sessionsLeft: 0 });
    },
    load: async () => ({ ok: true, lines: ["# Retry uploads", "Wait two seconds, then try again."] }),
    send: async (target) => {
      sent.push(target);
      return { outcome: "sent", line: "sent retry-worker" };
    },
    decide: async (target, artifact) => {
      decided.push(target);
      marks.set(artifact.label, target.decision);
      return { outcome: "sent", line: "sent retry-worker" };
    },
    findMark: (artifact) => marks.get(artifact.label),
  };
  return { deps, sent, decided };
}

/** Opens a panel on the fake deps and waits for the list read. */
async function openPanel(deps) {
  const panel = new ArtifactPanel(deps, () => {}, () => {});
  panel.startList(false);
  await settle();
  return panel;
}

/** Lets the panel's pending reads and sends finish. */
function settle() {
  return new Promise((resolve) => setImmediate(resolve));
}

/** Presses each key in order on a phone-sized screen. */
async function press(panel, ...keys) {
  for (const key of keys) {
    panel.press(key, PHONE);
    await settle();
  }
}

/** The drawn screen as plain text rows. */
function showText(panel) {
  return panel.draw(PHONE).map((line) => line.map((part) => part.text).join(""));
}

/** Terminal columns of the test's text, where each Japanese character takes two. */
const columns = (row) => [...row].reduce((sum, char) => sum + (/[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]/u.test(char) ? 2 : 1), 0);

/** A typed key, such as `text("j")`. */
const text = (value) => ({ name: "text", text: value });

describe("ArtifactPanel", () => {
  /** A phone shows 40 columns, so a wider row would wrap and push the keys off the screen. */
  test("draws exactly the phone's rows and columns", async () => {
    const { deps } = makeDeps();
    const panel = await openPanel(deps);

    const rows = showText(panel);

    assert.equal(rows.length, 16);
    assert.ok(rows.every((row) => columns(row) <= 40));
    assert.match(rows[0], /Artifacts/);
    assert.ok(rows.some((row) => row.includes("y approve")));
  });

  /** Vault notes hold wide text such as Japanese, and long drafts; a row wider than 40 columns is cut off. */
  test("fits wide text on phone screens", async () => {
    const { deps } = makeDeps();
    deps.load = async () => ({ ok: true, lines: ["日本語".repeat(10), "x".repeat(90)] });
    const panel = await openPanel(deps);

    await press(panel, { name: "enter" });
    const reader = showText(panel);
    await press(panel, text("c"), text("長い".repeat(30)));
    const comment = showText(panel);

    for (const rows of [reader, comment]) {
      assert.equal(rows.length, 16);
      assert.ok(rows.every((row) => columns(row) <= 40), rows.find((row) => columns(row) > 40));
    }
    assert.ok(reader.some((row) => row.includes("日本語")));
  });

  /** The user's comment must reach the worker with the line the cursor was on. */
  test("sends a typed line comment", async () => {
    const { deps, sent } = makeDeps();
    const panel = await openPanel(deps);

    await press(panel, { name: "enter" }, text("j"), text("c"), text("too"), text(" slow"), { name: "enter" });

    assert.deepEqual(sent, [{ session: "retry-worker", fileName: "DEMO-12 Retry uploads.md", scope: { kind: "line", line: 2 }, text: "too slow" }]);
    assert.ok(showText(panel).some((row) => row.includes("sent retry-worker")));
  });

  /** An approval goes to the worker and marks the row, so the user sees it was taken. */
  test("approves the selected artifact with y", async () => {
    const { deps, decided } = makeDeps();
    const panel = await openPanel(deps);

    await press(panel, text("y"));

    assert.deepEqual(decided, [{ session: "retry-worker", fileName: "DEMO-12 Retry uploads.md", decision: "approved" }]);
    assert.ok(showText(panel).some((row) => row.includes("✓ plan")));
  });
});

describe("ArtifactPanel while a decision sends", () => {
  /** A second `y` while the first approval is on its way must not approve the plan twice. */
  test("ignores keys until the send ends", async () => {
    const { deps, decided } = makeDeps();
    let finish;
    const decide = deps.decide;
    deps.decide = (target, artifact) => new Promise((resolve) => (finish = () => resolve(decide(target, artifact))));
    let closed = false;
    const panel = new ArtifactPanel(deps, () => {}, () => (closed = true));
    panel.startList(false);
    await settle();

    await press(panel, text("y"), text("y"), { name: "escape" });
    const whilePending = decided.length;
    finish();
    await settle();
    await settle();

    assert.equal(whilePending, 0);
    assert.equal(decided.length, 1);
    assert.equal(closed, false);
  });
});

describe("readKeyEvent", () => {
  /** OpenTUI names Enter `return`, and the host's own ctrl keys, such as ctrl+c, must pass through. */
  test("maps host key events to screen keys", () => {
    assert.deepEqual(readKeyEvent({ name: "return", sequence: "\r" }), { name: "enter" });
    assert.deepEqual(readKeyEvent({ name: "y", sequence: "y" }), { name: "text", text: "y" });
    assert.deepEqual(readKeyEvent({ name: "space", sequence: " " }), { name: "text", text: " " });
    assert.equal(readKeyEvent({ name: "c", sequence: "\x03", ctrl: true }), null);
  });
});
