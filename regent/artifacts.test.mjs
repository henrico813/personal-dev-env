import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  applySendResult,
  buildCommentMessage,
  fenceFrontMatter,
  keepWaitingArtifacts,
  makeListState,
  mapRowsToSourceLines,
  openReader,
  orderDocParts,
  parseDocNames,
  parseReportNoteNames,
  pressScreenKey,
  readSendResult,
  refreshListState,
  showReaderPage,
  wrapSourceLines,
} from "./artifacts.ts";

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

describe("parseDocNames", () => {
  /**
   * The list shows only the design docs and research notes this finds,
   * so a missed name hides a doc the user wants to read, a link's alias
   * or heading kept in the name makes a row that never opens, and a
   * repeat shows the doc twice.
   */
  test("finds doc links once, in card order", () => {
    const sections = {
      Notes: "- See [[DESIGN-Retry uploads|the design]] and [[DEMO-12 Retry uploads]].",
      Appendix: "- Sources in [[RESEARCH-Retry limits#Sources]].",
      Log: '- 2026-12-30 note (retry-2): Design doc "DESIGN-Retry uploads.md"',
    };

    assert.deepEqual(parseDocNames(sections), ["DESIGN-Retry uploads", "RESEARCH-Retry limits"]);
  });

  /**
   * `card note` writes plain text, so a Log line names a doc in quotes.
   * Quotes elsewhere in a card often name another card's notes, so they
   * must not add rows.
   */
  test("reads quoted names only in Log", () => {
    const sections = {
      Appendix: '- The note "RESEARCH-Upload sizes.md" belongs to another card.',
      Log: '- 2026-12-30 note (retry-2): Design docs "DESIGN-Retry uploads.md" and `DESIGN-Retry screens`',
    };

    assert.deepEqual(parseDocNames(sections), ["DESIGN-Retry uploads", "DESIGN-Retry screens"]);
  });
});

describe("parseReportNoteNames", () => {
  /**
   * A research worker's card may name no note, so its report is the only
   * record of the note it wrote. A report gives the note's full path,
   * with spaces, or its name in quotes, and two names on one line must
   * stay two, or the row never opens.
   */
  test("finds paths and quoted names in order", () => {
    const report = [
      "Research note written: /vault/Notes/RESEARCH-Sync issues (part 1).md",
      'Design "DESIGN-Retry uploads" and RESEARCH-Retry limits.md are linked.',
      "Handoff /state/handoffs/20261230-retry.md, report report-retry.md",
    ].join("\n");

    assert.deepEqual(parseReportNoteNames(report), ["RESEARCH-Sync issues (part 1)", "DESIGN-Retry uploads", "RESEARCH-Retry limits"]);
  });
});

describe("orderDocParts", () => {
  /**
   * A design doc's part pages must list in the order its main page
   * links them, so the user reads them in the order the doc was written.
   * A link with an alias or a table's escaped pipe still counts, and a
   * part the main page never links must still list, last.
   */
  test("orders by main page links, unlinked last", () => {
    const parts = ["DESIGN-Retry - Tests", "DESIGN-Retry - UI", "DESIGN-Retry - Appendix", "DESIGN-Retry - Interfaces"];
    const main = ["# Retry", "- [[DESIGN-Retry - UI|UI]]", "| [[DESIGN-Retry - Interfaces\\|Interfaces]] |", "- [[DESIGN-Retry - Tests]]"];

    assert.deepEqual(orderDocParts(parts, main), ["DESIGN-Retry - UI", "DESIGN-Retry - Interfaces", "DESIGN-Retry - Tests", "DESIGN-Retry - Appendix"]);
  });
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
   * The first line tells the agent that the user wrote the comment in
   * regent, and the agent needs the file and line to act on it.
   */
  test("names the file, scope and comment", () => {
    const message = buildCommentMessage({
      session: "retry-plan",
      fileName: "DEMO-12 Retry uploads.md",
      scope: { kind: "line", line: 12 },
      text: "  keep the retry limit explicit ",
    });

    assert.equal(
      message,
      [
        "Regent: the user commented on your artifact.",
        "Artifact: DEMO-12 Retry uploads.md",
        "Scope: line 12",
        "Comment: keep the retry limit explicit",
        "Answer in your next report.",
      ].join("\n"),
    );
  });
});

describe("makeListState", () => {
  /**
   * The user reads the newest work first, so files sort by their last
   * change across sessions. Each row must still sit under its own
   * session's heading, or a comment goes to the wrong worker.
   */
  test("lists newest file first under its session", () => {
    const note = (label, modified) => ({ kind: "design", label, source: { kind: "file", path: `/vault/${label}.md`, modified } });
    const sessions = [
      { name: "retry-plan", card: "DEMO-12", artifacts: [note("Retry", 100), note("Retry - UI", 300)] },
      { name: "cache-fix", card: "DEMO-14", artifacts: [note("Cache", 200)] },
    ];

    const { rows } = makeListState(sessions);

    const shown = rows.map((row) => (row.kind === "session" ? `# ${row.name}` : row.artifact.label));
    assert.deepEqual(shown, ["# retry-plan", "Retry - UI", "# cache-fix", "Cache", "# retry-plan", "Retry"]);
  });
});

describe("keepWaitingArtifacts", () => {
  const path = "/vault/DESIGN-Retry.md";
  /** One session whose one design doc file last changed at 100. */
  const sessions = [{ name: "retry-plan", card: "DEMO-12", artifacts: [{ kind: "design", label: "Retry", source: { kind: "file", path, modified: 100 } }] }];
  const cases = [
    { name: "hides an approved file, even changed", saved: { decision: "approved", at: 50, modified: 90 }, cutoff: undefined, kept: [] },
    { name: "hides an unchanged rejected file", saved: { decision: "rejected", at: 150, modified: 100 }, cutoff: undefined, kept: [] },
    { name: "shows a rejected file once changed", saved: { decision: "rejected", at: 50, modified: 90 }, cutoff: undefined, kept: [path] },
    { name: "shows a file decided since the cutoff", saved: { decision: "approved", at: 150, modified: 100 }, cutoff: 120, kept: [path] },
  ];
  for (const { name, saved, cutoff, kept } of cases) {
    /**
     * The list holds only what waits on the user's review. An approval
     * hides a file for good, but a file its agent changed after a
     * rejection must come back, or the fix is never reviewed. A row the
     * user decides while the screen is open must stay, with its mark.
     */
    test(name, () => {
      const waiting = keepWaitingArtifacts(sessions, () => saved, cutoff);

      assert.deepEqual(
        waiting[0].artifacts.map((artifact) => artifact.source.path),
        kept,
      );
    });
  }
});

describe("refreshListState", () => {
  const cases = [
    { name: "keeps selected note after a move", moved: true, label: "Cache" },
    { name: "selects newest note before a move", moved: false, label: "Retry" },
  ];
  for (const { name, moved, label } of cases) {
    /**
     * Rows arrive while the user moves through the list. Once the user
     * moved, a row that lands above the selected one must not move the
     * selection to another note. Before that, the newest row must stay
     * selected, or the list opens in its middle.
     */
    test(name, () => {
      const note = (title, modified) => ({ kind: "design", label: title, source: { kind: "file", path: `/vault/${title}.md`, modified } });
      const older = { name: "cache-fix", card: "DEMO-14", artifacts: [note("Cache", 100)] };
      const list = { ...makeListState([older]), moved };

      const newer = { name: "retry-plan", card: "DEMO-12", artifacts: [note("Retry", 300), note("Retry - UI", 200)] };
      const next = refreshListState(list, [newer, older]);

      assert.equal(next.rows[next.selected].artifact.label, label);
    });
  }
});

describe("pressScreenKey", () => {
  /** The design doc that the sample list holds. */
  const artifact = { kind: "design", label: "Retry uploads", source: { kind: "file", path: "/vault/DESIGN-Retry uploads.md" } };

  /** A list with one session and its one design doc. */
  function makeSampleList() {
    return makeListState([{ name: "retry-plan", card: "DEMO-12", artifacts: [artifact] }]);
  }

  /** The reader open on the sample design doc. */
  function openSampleReader() {
    return openReader(makeSampleList(), "retry-plan", artifact, "DESIGN-Retry uploads.md", ["# Design", "", "Line three"]);
  }

  /** A 10-row reader that wraps plain text at 39 columns. */
  const viewport = { rows: 10, layOut: (lines) => wrapSourceLines(lines, 39) };

  /** Feeds each key to the screen in turn, and returns the last screen and effect. */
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
     * A decision must go to the session whose row the user picked and
     * name the artifact's file, or the wrong agent acts on it.
     */
    test(`${letter} in the ${where} sends ${decision}`, () => {
      const { effect } = pressKeys(open(), [{ name: "text", text: letter }]);

      assert.deepEqual(effect, {
        kind: "decide",
        session: "retry-plan",
        artifact,
        target: { session: "retry-plan", fileName: "DESIGN-Retry uploads.md", decision },
      });
    });
  }

  /** A list of two sessions with four design docs each, for paging. */
  function makeLongList() {
    const note = (label) => ({ kind: "design", label, source: { kind: "file", path: `/vault/DESIGN-${label}.md` } });
    const session = (name, card) => ({ name, card, artifacts: ["A", "B", "C", "D"].map((part) => note(`${name} ${part}`)) });
    return makeListState([session("retry-plan", "DEMO-12"), session("cache-fix", "DEMO-14")]);
  }

  /** Returns the label of the selected row. */
  function readSelectedLabel(screen) {
    return screen.list.rows[screen.list.selected].artifact.label;
  }

  /**
   * A phone keyboard has no Page Down, so space and `b` must page a
   * long list. A page that lands on a session heading must select an
   * artifact, or `enter` opens nothing.
   */
  test("space and b page the list", () => {
    // Five rows make a page of four, so from `retry-plan A` it lands on the `cache-fix` heading.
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
   * `c` must comment on the line under the cursor, and the message must
   * go to the session whose row the user picked, or the agent edits the
   * wrong line or never sees the comment.
   */
  test("sends line comment to picked session", () => {
    const typed = [..."fix it"].map((text) => ({ name: "text", text }));
    const keys = [{ name: "text", text: "j" }, { name: "text", text: "j" }, { name: "text", text: "c" }, ...typed, { name: "enter" }];

    const { effect } = pressKeys(openSampleReader(), keys);

    assert.deepEqual(effect, {
      kind: "send",
      target: { session: "retry-plan", fileName: "DESIGN-Retry uploads.md", scope: { kind: "line", line: 3 }, text: "fix it" },
    });
  });

  /** Returns a design doc part page of the sample doc, such as `Retry uploads - UI`. */
  function makePart(name) {
    return { kind: "design", label: `Retry uploads - ${name}`, source: { kind: "file", path: `/vault/DESIGN-Retry uploads - ${name}.md` } };
  }

  /** The reader open on the sample doc's main page, with its two part pages. */
  function openDocReader() {
    const doc = { ...artifact, parts: [makePart("UI"), makePart("Tests")] };
    return openReader(makeSampleList(), "retry-plan", doc, "DESIGN-Retry uploads.md", ["# Design"]);
  }

  /**
   * A doc's part pages have no row in the list, so `p` and `P` are the
   * only way to read them. The ends must wrap, or the user is stuck on
   * the last page, and a long doc takes a press per page to go back.
   */
  test("p and P wrap the doc's pages", () => {
    const reader = openDocReader();
    const onLast = { ...reader, doc: showReaderPage(reader.doc, 2, "DESIGN-Retry uploads - Tests.md", ["# Tests"]) };

    const next = pressKeys(reader, [{ name: "text", text: "p" }]).effect;
    const back = pressKeys(reader, [{ name: "text", text: "P" }]).effect;
    const wrapped = pressKeys(onLast, [{ name: "text", text: "p" }]).effect;

    assert.deepEqual(next, { kind: "turn", page: 1, artifact: makePart("UI") });
    assert.deepEqual(back, { kind: "turn", page: 2, artifact: makePart("Tests") });
    assert.deepEqual(wrapped, { kind: "turn", page: 0, artifact: reader.doc.artifact });
  });

  /**
   * On a part page a comment must name the part, or the agent edits the
   * wrong file. `y` must still decide the doc, since only the doc has a
   * row that waits on the user.
   */
  test("comments name the part, y the doc", () => {
    const reader = openDocReader();
    const onPart = { ...reader, doc: showReaderPage(reader.doc, 1, "DESIGN-Retry uploads - UI.md", ["# UI"]) };

    const comment = pressKeys(onPart, [{ name: "text", text: "f" }, { name: "text", text: "x" }, { name: "enter" }]).effect;
    const decision = pressKeys(onPart, [{ name: "text", text: "y" }]).effect;

    assert.equal(comment.target.fileName, "DESIGN-Retry uploads - UI.md");
    assert.equal(decision.target.fileName, "DESIGN-Retry uploads.md");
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
