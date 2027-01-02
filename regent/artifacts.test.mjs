import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  applyDecisionResult,
  applyLocalDecision,
  applySendResult,
  buildCommentMessage,
  buildHubCommentMessage,
  createArtifactSession,
  fenceFrontMatter,
  keepWaitingArtifacts,
  makeListState,
  mapRowsToSourceLines,
  openReader,
  pickRenderMode,
  pressScreenKey,
  readSendResult,
  refreshListState,
  showReaderPage,
  wrapSourceLines,
} from "./artifacts.ts";

/** Builds a minimal readable file artifact for tests. */
function makeArtifact(overrides = {}) {
  return {
    id: "a1",
    kind: "plan",
    label: "DEMO-12 Retry plan",
    source: { kind: "file", path: "/notes/DEMO-12 Retry plan.md", stored: false, modified: 100 },
    decision: null,
    waiting: true,
    ...overrides,
  };
}

describe("wrapSourceLines", () => {
  /**
   * Labels, notices and drafts must break only at spaces, except a word
   * wider than a row, such as a URL, whose end a cut row would hide.
   */
  test("splits only words wider than a row", () => {
    const url = "https://example.com/a/very/long/path/that/is/wider/than/the/screen";
    const rows = wrapSourceLines(["# Title", "one two three four five six seven", url], 15);

    assert.deepEqual(rows, [
      { text: "# Title", sourceLine: 1 },
      { text: "one two three", sourceLine: 2 },
      { text: "four five six", sourceLine: 2 },
      { text: "seven", sourceLine: 2 },
      { text: "https://example", sourceLine: 3 },
      { text: ".com/a/very/lon", sourceLine: 3 },
      { text: "g/path/that/is/", sourceLine: 3 },
      { text: "wider/than/the/", sourceLine: 3 },
      { text: "screen", sourceLine: 3 },
    ]);
  });
});

describe("pickRenderMode", () => {
  const cases = [
    { id: "diff-kind", kind: "diff", file: "a1.txt", mode: "diff" },
    { id: "patch-file", kind: "text", file: "fix.patch", mode: "diff" },
    { id: "plain-txt", kind: "text", file: "notes.txt", mode: "plain" },
    { id: "ts-file", kind: "code", file: "app.ts", mode: "plain" },
    { id: "plan-md", kind: "plan", file: "DEMO-12 Plan.md", mode: "markdown" },
    { id: "pr-txt", kind: "pr", file: "pr.txt", mode: "markdown" },
  ];
  for (const { id, kind, file, mode } of cases) {
    /**
     * Unified diffs, plain text logs and source files break when reflowed
     * as markdown, while plans and PR text need markdown formatting.
     */
    test(`picks ${mode} for ${id}`, () => {
      assert.equal(pickRenderMode(kind, file), mode);
    });
  }
});

describe("mapRowsToSourceLines", () => {
  /**
   * The reader shows rendered markdown, so a line comment must still name
   * the file line the row came from, or the agent edits the wrong line.
   * The rows are what Pi's renderer draws for the source.
   */
  test("maps wrapped and table rows to lines", () => {
    const source = ["# Retry uploads", "", "Retry each upload three times before it fails.", "", "| Step | Limit |", "| --- | --- |", "| retry | 3 |"];
    const rows = [
      "Retry uploads",
      "",
      "Retry each upload three",
      "times before it fails.",
      "",
      "┌───────┬───────┐",
      "│ Step  │ Limit │",
      "├───────┼───────┤",
      "│ retry │ 3     │",
      "└───────┴───────┘",
    ];

    assert.deepEqual(mapRowsToSourceLines(rows, source), [1, 1, 3, 3, 3, 3, 5, 5, 7, 7]);
  });
});

describe("fenceFrontMatter", () => {
  const cases = [
    { id: "closed", lines: ["---", "tags: x", "---", "# Note"], fenced: ["```yaml", "tags: x", "```", "# Note"] },
    { id: "unclosed", lines: ["---", "# Note", "Text"], fenced: ["---", "# Note", "Text"] },
  ];
  for (const { id, lines, fenced } of cases) {
    /**
     * Most vault notes start with front matter. The fence must keep the
     * line count, or every line comment names the wrong line, and a
     * note whose `---` never closes must not turn into one code block.
     */
    test(`fences ${id} front matter by line`, () => {
      assert.deepEqual(fenceFrontMatter(lines), fenced);
    });
  }
});

describe("readSendResult", () => {
  const cases = [
    { id: "not-sent", code: 1, stdout: "", stderr: "hub: not sent retry-plan: Herdr refused\n", timedOut: false, outcome: "not-sent", line: "not sent retry-plan: Herdr refused" },
    { id: "unsure", code: 1, stdout: "", stderr: "hub: unsure retry-plan: no echo; see sends/a.md\n", timedOut: false, outcome: "unsure", line: "unsure retry-plan: no echo; see sends/a.md" },
    { id: "sent-but", code: 1, stdout: "", stderr: "hub: sent retry-plan, but cannot write the log\n", timedOut: false, outcome: "sent", line: "sent retry-plan, but cannot write the log" },
    { id: "timeout", code: 1, stdout: "", stderr: "", timedOut: true, outcome: "unsure", line: "hub send timed out" },
    { id: "other-error", code: 1, stdout: "", stderr: "hub: run folder is locked\n", timedOut: false, outcome: "unsure", line: "run folder is locked" },
  ];
  for (const { id, code, stdout, stderr, timedOut, outcome, line } of cases) {
    /**
     * Only `not-sent` may offer a one-key retry. Reading a send that may
     * have arrived as `not-sent` would let the user deliver a duplicate.
     */
    test(`reads ${id} as ${outcome}`, () => {
      assert.deepEqual(readSendResult(code, stdout, stderr, timedOut), { outcome, line });
    });
  }
});

describe("buildCommentMessage", () => {
  /**
   * Worker comments must name the artifact ID, title, file and scope,
   * and include `hub artifacts show` for stored stdin bodies so the
   * worker can inspect exact lines.
   */
  test("includes show hint for stored stdin body", () => {
    const message = buildCommentMessage({
      artifactId: "a3",
      title: "Login diff",
      session: "retry-impl",
      owner: "worker",
      path: "/state/hub/artifacts/a3.diff",
      fileName: "a3.diff",
      stored: true,
      scope: { kind: "line", line: 12 },
      text: "  keep the retry limit explicit ",
    });

    assert.equal(
      message,
      [
        "Regent: the user commented on your artifact.",
        "Artifact: a3 (Login diff)",
        "File: a3.diff",
        "Read with: hub artifacts show a3",
        "Scope: line 12",
        "Comment: keep the retry limit explicit",
        "Answer in your next report.",
      ].join("\n"),
    );
  });
});

describe("buildHubCommentMessage", () => {
  /**
   * Hub comments and gone-worker fallbacks must include the full path
   * and name any gone session so the hub can act on the comment.
   */
  test("includes gone session note for hub", () => {
    const message = buildHubCommentMessage(
      {
        artifactId: "a4",
        title: "DEMO-12 Plan",
        session: "old-worker",
        owner: "worker",
        path: "/notes/DEMO-12 Plan.md",
        fileName: "DEMO-12 Plan.md",
        stored: false,
        scope: { kind: "file" },
        text: "looks ready",
      },
      "old-worker",
    );

    assert.equal(
      message,
      [
        "Regent: the user commented on an artifact in /artifacts.",
        "Artifact: a4 (DEMO-12 Plan)",
        "File: /notes/DEMO-12 Plan.md",
        "Session: old-worker is gone, so regent sent this to you instead.",
        "Scope: whole file",
        "Comment: looks ready",
      ].join("\n"),
    );
  });
});

describe("makeListState", () => {
  /**
   * The user reads the newest work first, so files sort by their last
   * change across sessions. Each row must still sit under its own
   * session's heading, or a comment goes to the wrong agent.
   */
  test("lists newest artifact first under its session", () => {
    const sessions = [
      {
        name: "retry-plan",
        session: "retry-plan",
        owner: "worker",
        card: "DEMO-12",
        artifacts: [
          makeArtifact({ id: "a1", label: "Old plan", source: { kind: "file", path: "/a1.md", stored: false, modified: 100 } }),
          makeArtifact({ id: "a2", kind: "diff", label: "New diff", source: { kind: "file", path: "/a2.diff", stored: true, modified: 300 } }),
        ],
      },
      {
        name: "kanban-hub-9",
        session: "kanban-hub-9",
        owner: "hub",
        card: "DEMO-14",
        artifacts: [
          makeArtifact({ id: "a3", kind: "pr", label: "PR #9 text", source: { kind: "file", path: "/a3.md", stored: true, modified: 200 } }),
        ],
      },
    ];

    const { rows } = makeListState(sessions);

    const shown = rows.map((row) => (row.kind === "session" ? `# ${row.name}` : row.artifact.label));
    assert.deepEqual(shown, ["# retry-plan", "New diff", "# kanban-hub-9", "PR #9 text", "# retry-plan", "Old plan"]);
  });
});

describe("keepWaitingArtifacts", () => {
  /**
   * Decided rows from earlier opens stay hidden, while a row decided
   * since `cutoff` stays in view with its mark until the next open.
   */
  test("keeps waiting and post cutoff rows", () => {
    const sessions = [
      {
        name: "retry-plan",
        session: "retry-plan",
        owner: "worker",
        card: "DEMO-12",
        artifacts: [
          makeArtifact({ id: "a1", waiting: true }),
          makeArtifact({ id: "a2", waiting: false, decision: { decision: "approved", at: 50, modified: 100 } }),
          makeArtifact({ id: "a3", waiting: false, decision: { decision: "rejected", at: 150, modified: 100 } }),
        ],
      },
    ];

    const kept = keepWaitingArtifacts(sessions, 120)[0].artifacts.map((artifact) => artifact.id);

    assert.deepEqual(kept, ["a1", "a3"]);
  });
});

describe("applyLocalDecision", () => {
  /**
   * Recording a decision locally right after `hub artifacts decide`
   * clears the waiting flag and stores the decision so the open screen
   * and yellow count update at once.
   */
  test("marks decided artifact not waiting locally", () => {
    const sessions = [
      {
        name: "retry-plan",
        session: "retry-plan",
        owner: "worker",
        card: "DEMO-12",
        artifacts: [makeArtifact({ id: "a1", waiting: true })],
      },
    ];

    const updated = applyLocalDecision(sessions, "a1", { decision: "approved", at: 200, modified: 100 });

    assert.equal(updated[0].artifacts[0].waiting, false);
    assert.equal(updated[0].artifacts[0].decision.decision, "approved");
  });
});

describe("refreshListState", () => {
  const cases = [
    { name: "keeps selected artifact after a move", moved: true, id: "a1" },
    { name: "selects newest artifact before a move", moved: false, id: "a2" },
  ];
  for (const { name, moved, id } of cases) {
    /**
     * Once the user moved the selection, a reload that adds a newer
     * item above it must keep the same artifact ID selected.
     */
    test(name, () => {
      const older = {
        name: "cache-fix",
        session: "cache-fix",
        owner: "worker",
        card: "DEMO-14",
        artifacts: [makeArtifact({ id: "a1", label: "Cache", source: { kind: "file", path: "/a1.md", stored: false, modified: 100 } })],
      };
      const list = { ...makeListState([older]), moved };
      const newer = {
        name: "retry-plan",
        session: "retry-plan",
        owner: "worker",
        card: "DEMO-12",
        artifacts: [makeArtifact({ id: "a2", label: "Retry", source: { kind: "file", path: "/a2.md", stored: false, modified: 300 } })],
      };

      const next = refreshListState(list, [newer, older]);

      assert.equal(next.rows[next.selected].artifact.id, id);
    });
  }

  /**
   * Keeping a decided row at the top of the list must not pull an
   * unmoved selection onto it when a refresh arrives; selection must
   * land on the first waiting artifact.
   */
  test("skips decided row before a move", () => {
    const decided = makeArtifact({
      id: "a1",
      label: "DEMO-12 Retry plan",
      waiting: false,
      decision: { decision: "approved", at: 200, modified: 200 },
      source: { kind: "file", path: "/notes/a1.md", stored: false, modified: 200 },
    });
    const waiting = makeArtifact({
      id: "a2",
      label: "Auth diff",
      source: { kind: "file", path: "/notes/a2.diff", stored: true, modified: 100 },
    });
    const sessions = [{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [decided, waiting] }];
    const list = { ...makeListState(sessions), moved: false };

    const next = refreshListState(list, sessions);

    assert.equal(next.rows[next.selected].artifact.id, "a2");
  });
});

describe("pressScreenKey", () => {
  /** Sample plan artifact shared by key tests. */
  const artifact = makeArtifact({ id: "a1", kind: "plan", label: "DEMO-12 Retry plan" });

  /** A list with one worker session and one plan artifact. */
  function makeSampleList() {
    return makeListState([{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [artifact] }]);
  }

  /** The reader open on the sample plan artifact. */
  function openSampleReader() {
    return openReader(
      makeSampleList(),
      "retry-plan",
      "retry-plan",
      "worker",
      artifact,
      "/notes/DEMO-12 Retry plan.md",
      ["# Plan", "", "Line three"],
    );
  }

  /** A 10-row reader that wraps plain text at 39 columns. */
  const viewport = { rows: 10, layOut: (lines) => wrapSourceLines(lines, 39) };

  /** Feeds each key to the screen in turn and returns the last result. */
  function pressKeys(screen, keys) {
    let result = { screen, effect: { kind: "none" } };
    for (const key of keys) result = pressScreenKey(result.screen, key, viewport);
    return result;
  }

  const decisionCases = [
    { where: "list", open: () => ({ kind: "list", list: makeSampleList() }), letter: "y", decision: "approved" },
    { where: "reader", open: openSampleReader, letter: "n", decision: "rejected" },
  ];
  for (const { where, open, letter, decision } of decisionCases) {
    /**
     * A decision must carry the artifact ID, owner and path so hub and
     * worker deliveries reach the right place and persist cleanly.
     */
    test(`${letter} in the ${where} sends ${decision}`, () => {
      const { effect } = pressKeys(open(), [{ name: "text", text: letter }]);

      assert.deepEqual(effect, {
        kind: "decide",
        session: "retry-plan",
        artifact,
        target: {
          artifactId: "a1",
          title: "DEMO-12 Retry plan",
          session: "retry-plan",
          owner: "worker",
          path: "/notes/DEMO-12 Retry plan.md",
          fileName: "DEMO-12 Retry plan.md",
          stored: false,
          decision,
        },
      });
    });
  }

  /** A list of two sessions with four artifacts each for paging tests. */
  function makeLongList() {
    const makeRow = (id, label) =>
      makeArtifact({ id, kind: "doc", label, source: { kind: "file", path: `/notes/${label}.md`, stored: false, modified: 100 } });
    return makeListState([
      { name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: ["A", "B", "C", "D"].map((part, at) => makeRow(`a${at + 1}`, `retry-plan ${part}`)) },
      { name: "cache-fix", session: "cache-fix", owner: "worker", card: "DEMO-14", artifacts: ["A", "B", "C", "D"].map((part, at) => makeRow(`a${at + 5}`, `cache-fix ${part}`)) },
    ]);
  }

  /** Returns the label of the selected row. */
  function readSelectedLabel(screen) {
    return screen.list.rows[screen.list.selected].artifact.label;
  }

  /**
   * A phone keyboard has no Page Down, so space and `b` must page
   * forward and back through a long artifact list.
   */
  test("space and b page the list", () => {
    const pageViewport = { ...viewport, rows: 5 };
    const start = { kind: "list", list: makeLongList() };

    const down = pressScreenKey(start, { name: "text", text: " " }, pageViewport).screen;
    const back = pressScreenKey(down, { name: "text", text: "b" }, pageViewport).screen;

    assert.equal(readSelectedLabel(down), "cache-fix A");
    assert.equal(readSelectedLabel(back), "retry-plan B");
  });

  /**
   * Pi sends a swipe as wheel events. The reader must move by the
   * event's rows, so a fast swipe goes far, and the list by one artifact
   * per event, as Pi's own lists do.
   */
  test("wheel moves reader rows and list artifacts", () => {
    const reader = pressKeys(openSampleReader(), [{ name: "wheel", rows: 2 }]).screen;
    const list = pressKeys({ kind: "list", list: makeLongList() }, [{ name: "wheel", rows: 3 }]).screen;

    assert.equal(reader.doc.cursor.line, 3);
    assert.equal(readSelectedLabel(list), "retry-plan B");
  });

  /** ctrl+g must open the artifact on screen in the editor, but never while the user types a comment. */
  test("editor key edits, except in a draft", () => {
    const reading = pressKeys(openSampleReader(), [{ name: "editor" }]);
    const drafting = pressKeys(openSampleReader(), [{ name: "text", text: "c" }, { name: "editor" }]);

    assert.deepEqual(reading.effect, { kind: "edit", artifact });
    assert.deepEqual(drafting.effect, { kind: "none" });
  });

  /**
   * `c` must build the full line comment target with artifact ID,
   * owner, path and source line so delivery reaches the right agent.
   */
  test("c sends line comment target", () => {
    const typed = [..."fix it"].map((text) => ({ name: "text", text }));
    const keys = [{ name: "text", text: "j" }, { name: "text", text: "j" }, { name: "text", text: "c" }, ...typed, { name: "enter" }];

    const { effect } = pressKeys(openSampleReader(), keys);

    assert.deepEqual(effect, {
      kind: "send",
      target: {
        artifactId: "a1",
        title: "DEMO-12 Retry plan",
        session: "retry-plan",
        owner: "worker",
        path: "/notes/DEMO-12 Retry plan.md",
        fileName: "DEMO-12 Retry plan.md",
        stored: false,
        scope: { kind: "line", line: 3 },
        text: "fix it",
      },
    });
  });

  /** Builds a sibling part page of the sample artifact. */
  function makePart(name) {
    return makeArtifact({
      id: `a1-${name}`,
      kind: "doc",
      label: name,
      source: { kind: "file", path: `/notes/Guide - ${name}.md`, stored: false },
    });
  }

  /** Opens a multi-page doc reader with two sibling parts. */
  function openDocReader() {
    const doc = makeArtifact({
      id: "a1",
      kind: "doc",
      label: "Guide",
      source: { kind: "file", path: "/notes/Guide.md", stored: false },
      parts: [makePart("UI"), makePart("Tests")],
    });
    return openReader(makeSampleList(), "retry-plan", "retry-plan", "worker", doc, "/notes/Guide.md", ["# Guide"]);
  }

  /**
   * A doc's part pages have no row in the list, so `p` and `P` are the
   * only way to read them. The ends must wrap, or the user is stuck on
   * the last page, and a long doc takes a press per page to go back.
   */
  test("p and P wrap the doc's pages", () => {
    const reader = openDocReader();
    const onLast = { ...reader, doc: showReaderPage(reader.doc, 2, "/notes/Guide - Tests.md", ["# Tests"]) };

    const next = pressKeys(reader, [{ name: "text", text: "p" }]).effect;
    const back = pressKeys(reader, [{ name: "text", text: "P" }]).effect;
    const wrapped = pressKeys(onLast, [{ name: "text", text: "p" }]).effect;

    assert.deepEqual(next, { kind: "turn", page: 1, artifact: makePart("UI") });
    assert.deepEqual(back, { kind: "turn", page: 2, artifact: makePart("Tests") });
    assert.deepEqual(wrapped, { kind: "turn", page: 0, artifact: reader.doc.artifact });
  });

  /**
   * On a part page a comment must name the part, or the agent edits the
   * wrong file. `y` must still decide the main doc, since only the doc
   * has a row that waits on the user.
   */
  test("comments name the part, y the doc", () => {
    const reader = openDocReader();
    const onPart = { ...reader, doc: showReaderPage(reader.doc, 1, "/notes/Guide - UI.md", ["# UI"]) };

    const comment = pressKeys(onPart, [{ name: "text", text: "f" }, { name: "text", text: "x" }, { name: "enter" }]).effect;
    const decision = pressKeys(onPart, [{ name: "text", text: "y" }]).effect;

    assert.equal(comment.target.fileName, "Guide - UI.md");
    assert.equal(decision.target.artifactId, "a1");
    assert.equal(decision.target.fileName, "Guide.md");
  });

  /**
   * After an `unsure` send the draft is read-only and `r` must do
   * nothing, since the comment may already have arrived.
   */
  test("offers no retry after an unsure send", () => {
    const sent = pressKeys(openSampleReader(), [{ name: "text", text: "f" }, { name: "text", text: "x" }, { name: "enter" }]);
    const doc = applySendResult(sent.screen.doc, { outcome: "unsure", line: "unsure retry-plan: timed out" });

    const { effect } = pressScreenKey({ ...sent.screen, doc }, { name: "text", text: "r" }, viewport);

    assert.deepEqual(effect, { kind: "none" });
  });
});

describe("applyDecisionResult", () => {
  /** Opens a sample reader screen for decision transition tests. */
  function openSampleReader() {
    const artifact = makeArtifact({ id: "a1", label: "DEMO-12 Retry plan" });
    const list = makeListState([{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [artifact] }]);
    return openReader(list, "retry-plan", "retry-plan", "worker", artifact, "/notes/DEMO-12 Retry plan.md", ["# Plan"]);
  }

  const successCases = [
    { decision: "approved", title: "DEMO-12 Retry plan", notice: "Approved: DEMO-12 Retry plan" },
    { decision: "rejected", title: "Login diff", notice: "Rejected: Login diff" },
  ];
  for (const { decision, title, notice } of successCases) {
    /**
     * Once a decision sends and saves, returning to the list with a
     * confirmation notice and an immediate refresh lets the user move
     * straight to the next item without pressing Escape or `r`.
     */
    test(`lists, notices and refreshes after ${decision}`, () => {
      const reader = openSampleReader();

      const next = applyDecisionResult(reader, { ok: true, artifactId: "a1", decision, title });

      assert.equal(next.screen.kind, "list");
      assert.deepEqual(next.screen.list.notice, { text: notice, tone: "done" });
      assert.equal(next.refresh, true);
    });
  }

  /**
   * Keeping decided rows in place must not trap the cursor on the item
   * just approved or rejected; selection must move straight to a waiting
   * row when the decision succeeds.
   */
  test("selects waiting row after decision", () => {
    const first = makeArtifact({ id: "a1", label: "DEMO-12 Retry plan", source: { kind: "file", path: "/notes/a1.md", stored: false, modified: 200 } });
    const second = makeArtifact({ id: "a2", label: "Auth diff", source: { kind: "file", path: "/notes/a2.diff", stored: true, modified: 100 } });
    const list = { ...makeListState([{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [first, second] }]), moved: true };
    const reader = openReader(list, "retry-plan", "retry-plan", "worker", first, "/notes/a1.md", ["# Plan"]);

    const next = applyDecisionResult(reader, { ok: true, artifactId: "a1", decision: "approved", title: "DEMO-12 Retry plan" });

    assert.equal(next.screen.list.rows[next.screen.list.selected].artifact.id, "a2");
  });

  /**
   * When sending or saving fails, staying in the reader with the error
   * notice and skipping refresh lets the user press `y` or `n` again.
   */
  test("keeps reader error without refresh on failure", () => {
    const reader = openSampleReader();

    const next = applyDecisionResult(reader, { ok: false, line: "hub artifacts decide failed" });

    assert.equal(next.screen.kind, "reader");
    assert.deepEqual(next.screen.doc.notice, { text: "hub artifacts decide failed", tone: "problem" });
    assert.equal(next.refresh, false);
  });
});

describe("createArtifactSession", () => {
  /** Builds a decision target for `artifact` with `decision`. */
  function makeDecisionTarget(artifact, decision) {
    return {
      artifactId: artifact.id,
      title: artifact.label,
      session: "retry-plan",
      owner: "worker",
      path: artifact.source.path,
      fileName: "DEMO-12 Retry plan.md",
      stored: false,
      decision,
    };
  }

  /**
   * Once send and save succeed, `decide` must return the confirmed
   * outcome and notify `onSaved` with the saved decision so the yellow
   * footer count updates immediately.
   */
  test("decide reports success and notifies listener", async () => {
    const first = makeArtifact({ id: "a1", label: "DEMO-12 Retry plan" });
    let clock = 200;
    const savedCalls = [];
    const session = createArtifactSession({
      readWaiting: async () => ({ ok: true, ownSession: "kanban-hub-1", sessions: [] }),
      sendDecision: async () => ({ outcome: "sent", line: "sent retry-plan" }),
      saveDecision: async () => ({ modified: 100, failure: null }),
      onSaved: (artifactId, saved) => savedCalls.push({ artifactId, saved }),
      now: () => clock,
    });

    const outcome = await session.decide(makeDecisionTarget(first, "approved"), first);

    assert.deepEqual(outcome, { ok: true, artifactId: "a1", decision: "approved", title: "DEMO-12 Retry plan" });
    assert.deepEqual(savedCalls, [{ artifactId: "a1", saved: { decision: "approved", at: 200, modified: 100 } }]);
  });

  /**
   * `hub artifacts --json` hides decided items right after save, so a
   * post-decision refresh must keep items decided during this open
   * marked in their previous place while pulling in newly added items.
   */
  test("keeps decided row marked in place", async () => {
    const first = makeArtifact({ id: "a1", label: "DEMO-12 Retry plan", source: { kind: "file", path: "/notes/a1.md", stored: false, modified: 200 } });
    const second = makeArtifact({ id: "a2", label: "Auth diff", source: { kind: "file", path: "/notes/a2.diff", stored: true, modified: 100 } });
    const added = makeArtifact({ id: "a3", label: "New card", source: { kind: "file", path: "/notes/a3.md", stored: false, modified: 300 } });
    const reads = [
      [{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [first, second] }],
      [{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [added, second] }],
    ];
    let clock = 100;
    const session = createArtifactSession({
      readWaiting: async () => ({ ok: true, ownSession: "kanban-hub-1", sessions: reads.shift() ?? [] }),
      sendDecision: async () => ({ outcome: "sent", line: "sent retry-plan" }),
      saveDecision: async () => ({ modified: 200, failure: null }),
      onSaved: () => {},
      now: () => clock,
    });

    await session.readList("open");
    clock = 200;
    await session.decide(makeDecisionTarget(first, "approved"), first);
    clock = 300;
    const refreshed = await session.readList("refresh");

    assert.equal(refreshed.ok, true);
    const ids = refreshed.sessions.flatMap((group) => group.artifacts.map((item) => item.id));
    assert.deepEqual(ids, ["a3", "a1", "a2"]);
    assert.equal(refreshed.sessions[0].card, "DEMO-12");
    assert.equal(session.findMark(first), "approved");
  });

  /**
   * A list read that started before a decision can still return that
   * item as waiting; resolving it late must not drop the newer kept
   * decision or its mark from later refreshes.
   */
  test("keeps decision across older pending read", async () => {
    const first = makeArtifact({ id: "a1", label: "DEMO-12 Retry plan", source: { kind: "file", path: "/notes/a1.md", stored: false, modified: 200 } });
    const second = makeArtifact({ id: "a2", label: "Auth diff", source: { kind: "file", path: "/notes/a2.diff", stored: true, modified: 100 } });
    let resolveStaleRead;
    let readCall = 0;
    let clock = 100;
    const session = createArtifactSession({
      readWaiting: () => {
        readCall += 1;
        if (readCall === 1) {
          return Promise.resolve({
            ok: true,
            ownSession: "kanban-hub-1",
            sessions: [{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [first, second] }],
          });
        }
        if (readCall === 2) {
          return new Promise((resolve) => {
            resolveStaleRead = resolve;
          });
        }
        return Promise.resolve({ ok: true, ownSession: "kanban-hub-1", sessions: [] });
      },
      sendDecision: async () => ({ outcome: "sent", line: "sent retry-plan" }),
      saveDecision: async () => ({ modified: 100, failure: null }),
      onSaved: () => {},
      now: () => clock,
    });

    await session.readList("open");
    clock = 150;
    await session.decide(makeDecisionTarget(first, "approved"), first);
    clock = 160;
    const staleRefresh = session.readList("refresh");
    clock = 200;
    await session.decide(makeDecisionTarget(second, "approved"), second);
    resolveStaleRead({
      ok: true,
      ownSession: "kanban-hub-1",
      sessions: [{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [second] }],
    });
    await staleRefresh;
    clock = 220;
    const latest = await session.readList("refresh");

    assert.equal(latest.ok, true);
    const ids = latest.sessions.flatMap((group) => group.artifacts.map((item) => item.id));
    assert.deepEqual(ids, ["a1", "a2"]);
    assert.equal(session.findMark(second), "approved");
  });

  /**
   * A manual `r` reload resets the open-time cutoff and clears kept
   * decisions so previously decided rows and marks leave the list.
   */
  test("drops decided rows and marks on reload", async () => {
    const first = makeArtifact({ id: "a1", label: "DEMO-12 Retry plan" });
    const decided = makeArtifact({
      id: "a1",
      label: "DEMO-12 Retry plan",
      waiting: false,
      decision: { decision: "approved", at: 200, modified: 100 },
    });
    const reads = [
      [{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [first] }],
      [{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [decided] }],
    ];
    let clock = 100;
    const session = createArtifactSession({
      readWaiting: async () => ({ ok: true, ownSession: "kanban-hub-1", sessions: reads.shift() ?? [] }),
      sendDecision: async () => ({ outcome: "sent", line: "sent retry-plan" }),
      saveDecision: async () => ({ modified: 100, failure: null }),
      onSaved: () => {},
      now: () => clock,
    });

    await session.readList("open");
    clock = 200;
    await session.decide(makeDecisionTarget(first, "approved"), first);
    clock = 300;
    const reloaded = await session.readList("reload");

    assert.equal(reloaded.ok, true);
    const ids = reloaded.sessions.flatMap((group) => group.artifacts.map((item) => item.id));
    assert.deepEqual(ids, []);
    assert.equal(session.findMark(decided), undefined);
  });

  /**
   * If a rejected artifact changes on disk and returns as waiting during
   * a refresh, `hub artifacts --json` still sends the earlier rejection;
   * the fresh waiting row must replace the kept copy and show no cross.
   */
  test("replaces kept row and mark on return", async () => {
    const first = makeArtifact({ id: "a1", label: "DEMO-12 Retry plan", waiting: true });
    const updated = makeArtifact({
      id: "a1",
      label: "DEMO-12 Retry plan",
      waiting: true,
      decision: { decision: "rejected", at: 200, modified: 100 },
      source: { kind: "file", path: "/notes/a1.md", stored: false, modified: 400 },
    });
    const reads = [
      [{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [first] }],
      [{ name: "retry-plan", session: "retry-plan", owner: "worker", card: "DEMO-12", artifacts: [updated] }],
    ];
    let clock = 100;
    const session = createArtifactSession({
      readWaiting: async () => ({ ok: true, ownSession: "kanban-hub-1", sessions: reads.shift() ?? [] }),
      sendDecision: async () => ({ outcome: "sent", line: "sent retry-plan" }),
      saveDecision: async () => ({ modified: 100, failure: null }),
      onSaved: () => {},
      now: () => clock,
    });

    await session.readList("open");
    clock = 200;
    await session.decide(makeDecisionTarget(first, "rejected"), first);
    clock = 300;
    const refreshed = await session.readList("refresh");

    assert.equal(refreshed.ok, true);
    const ids = refreshed.sessions.flatMap((group) => group.artifacts.map((item) => item.id));
    assert.deepEqual(ids, ["a1"]);
    assert.equal(session.findMark(updated), undefined);
  });

  /**
   * When delivering a decision fails, the store must not save it and
   * `decide` must return a failure without marking or notifying so the
   * reader stays open for a retry.
   */
  test("fails unsaved and unmarked on send error", async () => {
    const first = makeArtifact({ id: "a1", label: "DEMO-12 Retry plan" });
    let saveCalled = false;
    let onSavedCalled = false;
    const session = createArtifactSession({
      readWaiting: async () => ({ ok: true, ownSession: "kanban-hub-1", sessions: [] }),
      sendDecision: async () => ({ outcome: "not-sent", line: "not sent retry-plan: offline" }),
      saveDecision: async () => {
        saveCalled = true;
        return { modified: 100, failure: null };
      },
      onSaved: () => {
        onSavedCalled = true;
      },
    });

    const outcome = await session.decide(makeDecisionTarget(first, "approved"), first);

    assert.deepEqual(outcome, { ok: false, line: "not sent retry-plan: offline" });
    assert.equal(saveCalled, false);
    assert.equal(onSavedCalled, false);
    assert.equal(session.findMark(first), undefined);
  });

  /**
   * When delivery succeeds but saving the decision fails, `decide` must
   * report failure without marking or notifying so the reader stays open
   * with the error.
   */
  test("fails unmarked without notify on save error", async () => {
    const first = makeArtifact({ id: "a1", label: "DEMO-12 Retry plan" });
    let onSavedCalled = false;
    const session = createArtifactSession({
      readWaiting: async () => ({ ok: true, ownSession: "kanban-hub-1", sessions: [] }),
      sendDecision: async () => ({ outcome: "sent", line: "sent retry-plan" }),
      saveDecision: async () => ({ modified: 100, failure: "hub artifacts decide failed" }),
      onSaved: () => {
        onSavedCalled = true;
      },
    });

    const outcome = await session.decide(makeDecisionTarget(first, "rejected"), first);

    assert.deepEqual(outcome, { ok: false, line: "sent retry-plan; hub artifacts decide failed" });
    assert.equal(onSavedCalled, false);
    assert.equal(session.findMark(first), undefined);
  });
});
