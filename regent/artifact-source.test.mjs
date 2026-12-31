import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, test } from "node:test";
import { makeArtifactReader, readArtifact } from "./artifact-source.ts";
import { sendComment, sendDecision } from "./artifact-send.ts";

/** A scratch folder for every test here, removed after them. */
const ROOT = realpathSync(mkdtempSync(join(tmpdir(), "regent-artifacts-")));
after(() => rmSync(ROOT, { recursive: true, force: true }));

/** A vault folder with a design doc, one part page and a plan. */
const VAULT = join(ROOT, "vault");
mkdirSync(VAULT);
writeFileSync(join(VAULT, "DESIGN-Retry.md"), "# Retry\n\n- [[DESIGN-Retry - UI|UI]]\n");
writeFileSync(join(VAULT, "DESIGN-Retry - UI.md"), "# UI\n");
writeFileSync(join(VAULT, "DEMO-12 Retry uploads.md"), "# Plan\n");
writeFileSync(join(VAULT, "RESEARCH-Retry limits.md"), "# Limits\n");

/** A run folder that holds a report, which the list must never show. */
const RUN = join(ROOT, "run");
mkdirSync(RUN);
writeFileSync(join(RUN, "report-retry-plan.md"), "# Report\n");

/** A command result that worked and printed `stdout`. */
function ok(stdout) {
  return { stdout, stderr: "", code: 0, killed: false };
}

/** A fake `exec` whose `answer(command, args)` gives each result, or throws for an error. */
function fakeExec(answer) {
  return async (command, args) => answer(command, args);
}

/** `nobs find` that finds each note in VAULT by its name. */
function findInVault(args) {
  const path = join(VAULT, `${args[1]}.md`);
  const names = ["DESIGN-Retry", "DESIGN-Retry - UI", "DEMO-12 Retry uploads", "RESEARCH-Retry limits"];
  return names.includes(args[1]) ? ok(JSON.stringify({ status: "found", path })) : ok('{"status":"not_found"}');
}

/** `herdr agent list` with one agent for each name, none in the hub's own pane. */
function agentList(...names) {
  return ok(JSON.stringify({ result: { agents: names.map((name, at) => ({ name, pane_id: `p${at}` })) } }));
}

/** The snapshot `state` of a card that waits on the user's answer to a question. */
const WAITS_ON_ANSWER = { needs_owner: true, next: "AnswerQuestion" };

/**
 * A new hub state folder with each parked record given, and a board
 * snapshot with `cards`. By default DEMO-12 is active and DEMO-14 a
 * draft, both waiting on the user's answer, and DEMO-15 is done, so the
 * snapshot gives DEMO-15 no stage.
 */
function makePlaces(parked = [], cards = [
  { key: "DEMO-12", stage: "Active", state: WAITS_ON_ANSWER },
  { key: "DEMO-14", stage: "Draft", state: WAITS_ON_ANSWER },
]) {
  const stateFolder = mkdtempSync(join(ROOT, "state-"));
  mkdirSync(join(stateFolder, "parked"));
  for (const record of parked) writeFileSync(join(stateFolder, "parked", `${record.name}.json`), JSON.stringify(record));
  writeFileSync(join(stateFolder, "board-snapshot.json"), JSON.stringify({ card_keys: ["DEMO-12", "DEMO-14", "DEMO-15"], cards }));
  return { stateFolder, ownPane: "hub-pane" };
}

/** Reads the list once with a new reader and no screen. */
function readOnce(exec, places = makePlaces()) {
  return makeArtifactReader(exec, places).readList(RUN, () => {}, false);
}

/** A card that links one plan, which VAULT holds. */
const PLAN_CARD = ok(JSON.stringify({ plans: ["[[DEMO-12 Retry uploads]]"], sections: {} }));

describe("readArtifact", () => {
  /**
   * The reader must open only vault notes. A sibling folder with the
   * vault's name as a prefix, or a symlink inside the vault that points
   * out, would let a card open any file on the PC.
   */
  test("opens only files inside the vault", async () => {
    mkdirSync(join(ROOT, "vault2"));
    writeFileSync(join(ROOT, "vault2", "note.md"), "outside\n");
    writeFileSync(join(ROOT, "secret.md"), "outside\n");
    symlinkSync(join(ROOT, "secret.md"), join(VAULT, "link.md"));
    writeFileSync(join(VAULT, "..dots.md"), "inside\n");

    const sibling = await readArtifact(join(ROOT, "vault2", "note.md"), VAULT);
    const linked = await readArtifact(join(VAULT, "link.md"), VAULT);
    const dotted = await readArtifact(join(VAULT, "..dots.md"), VAULT);

    assert.equal(sibling.ok, false);
    assert.equal(linked.ok, false);
    assert.deepEqual(dotted, { ok: true, lines: ["inside"] });
  });

  /** When `nobs vault path` failed, the vault is unknown and nothing may open. */
  test("opens nothing when the vault is unknown", async () => {
    const read = await readArtifact(join(VAULT, "DESIGN-Retry.md"), null);

    assert.equal(read.ok, false);
  });

  /** The reader holds every line in memory, so a huge file must be refused, not read. */
  test("refuses a file over the size cap", async () => {
    writeFileSync(join(VAULT, "big.md"), "x".repeat(2_000_001));

    const read = await readArtifact(join(VAULT, "big.md"), VAULT);

    assert.deepEqual(read, { ok: false, message: "big.md is too large to read here" });
  });
});

describe("readList", () => {
  /**
   * The user decided the list shows plans, design docs and research
   * notes, and never handoffs or reports, though a card's Log names them.
   */
  test("lists only plans, docs and research", async () => {
    const log = [
      "- 2026-12-30 note (retry-plan): Paused; handoff /state/handoffs/20261230-retry.md",
      '- 2026-12-30 note (retry-plan): Report "report-retry-plan.md" and design "DESIGN-Retry.md"',
    ].join("\n");
    const card = { plans: ["[[DEMO-12 Retry uploads]]"], sections: { Notes: "[[RESEARCH-Retry limits]]", Log: log } };
    const exec = fakeExec((command, args) => {
      if (command === "herdr") return agentList("demo-12-retry");
      if (command === "card") return ok(JSON.stringify(card));
      return findInVault(args);
    });

    const list = await readOnce(exec);

    const rows = list.sessions[0].artifacts.map((artifact) => `${artifact.kind} ${artifact.label}`);
    assert.deepEqual(rows, ["plan DEMO-12 Retry uploads", "design Retry", "research Retry limits"]);
  });

  const partLinks = [
    { id: "alone", notes: "[[DESIGN-Retry - UI]]" },
    { id: "beside its doc", notes: "[[DESIGN-Retry - UI]] and [[DESIGN-Retry]]" },
  ];
  for (const { id, notes } of partLinks) {
    /**
     * A design doc's part pages must not each take a row, or one doc
     * fills the list. A card that links a part page, alone or beside the
     * doc, must give the doc's one row, with the part among its pages.
     */
    test(`folds a part linked ${id}`, async () => {
      const card = { plans: [], sections: { Notes: notes } };
      const exec = fakeExec((command, args) => {
        if (command === "herdr") return agentList("demo-12-retry");
        if (command === "card") return ok(JSON.stringify(card));
        return findInVault(args);
      });

      const list = await readOnce(exec);

      const rows = list.sessions[0].artifacts.map((artifact) => [artifact.label, (artifact.parts ?? []).map((part) => part.label)]);
      assert.deepEqual(rows, [["Retry", ["Retry - UI"]]]);
    });
  }

  /**
   * An agent often revises only a part page. The doc's row must take
   * that page's change time, or a doc the user rejected never comes
   * back for review.
   */
  test("dates a doc by its newest page", async () => {
    const folder = mkdtempSync(join(ROOT, "doc-"));
    const main = join(folder, "DESIGN-Cache.md");
    const part = join(folder, "DESIGN-Cache - UI.md");
    writeFileSync(main, "# Cache\n");
    writeFileSync(part, "# UI\n");
    utimesSync(main, new Date(2026, 0, 1), new Date(2026, 0, 1));
    utimesSync(part, new Date(2026, 0, 2), new Date(2026, 0, 2));
    const card = { plans: [], sections: { Notes: "[[DESIGN-Cache]]" } };
    const exec = fakeExec((command) => {
      if (command === "herdr") return agentList("demo-12-retry");
      if (command === "card") return ok(JSON.stringify(card));
      return ok(JSON.stringify({ status: "found", path: main }));
    });

    const list = await readOnce(exec);

    assert.equal(list.sessions[0].artifacts[0].source.modified, new Date(2026, 0, 2).getTime());
  });

  const sessionFailures = [
    { id: "herdr exits 1", answer: () => ({ stdout: "", stderr: "no herdr server\n", code: 1, killed: false }), step: "sessions", message: "no herdr server" },
    {
      id: "exec throws",
      answer: () => {
        throw new Error("disk gone");
      },
      step: "list",
      message: "Error: disk gone",
    },
  ];
  for (const { id, answer, step, message } of sessionFailures) {
    /** A list read that fails must name its step, never show an empty list. */
    test(`fails the list when ${id}`, async () => {
      const list = await readOnce(fakeExec(answer));

      assert.deepEqual(list, { ok: false, step, message });
    });
  }

  const missingRows = [
    { id: "card-exit-1", card: { stdout: "", stderr: "two notes have this key\n", code: 1, killed: false }, nobs: null, reason: "two notes have this key" },
    { id: "nobs-not-found", card: null, nobs: ok('{"status":"not_found"}'), reason: "not found" },
    { id: "nobs-ambiguous", card: null, nobs: ok('{"status":"ambiguous"}'), reason: "ambiguous name" },
  ];
  for (const { id, card, nobs, reason } of missingRows) {
    /** One card or note that cannot be read must give one missing row, so the rest of the list still opens. */
    test(`gives one missing row on ${id}`, async () => {
      const exec = fakeExec((command) => {
        if (command === "herdr") return agentList("demo-12-retry");
        if (command === "card") return card ?? PLAN_CARD;
        return nobs;
      });

      const list = await readOnce(exec);

      const artifacts = list.sessions[0].artifacts;
      assert.equal(artifacts.length, 1);
      assert.deepEqual(artifacts[0].source, { kind: "missing", reason });
    });
  }
});

describe("readList sessions", () => {
  /**
   * Many workers' names hold no card key, and a parked session is not
   * in Herdr at all. Without these cards their artifacts never list. An
   * older report may name a card the worker has left.
   */
  test("takes cards from newest report and parked", async () => {
    const run = mkdtempSync(join(ROOT, "run-"));
    writeFileSync(join(run, "report-retry-helper.1100.read"), "Merged DEMO-12.\n");
    writeFileSync(join(run, "report-retry-helper.md"), "DEMO-14 waits on the user's review.\n");
    utimesSync(join(run, "report-retry-helper.1100.read"), new Date(2026, 0, 1), new Date(2026, 0, 1));
    const places = makePlaces([{ name: "parked-docs", card: "DEMO-12" }]);
    const exec = fakeExec((command, args) => (command === "herdr" ? agentList("retry-helper") : command === "card" ? PLAN_CARD : findInVault(args)));

    const list = await makeArtifactReader(exec, places).readList(run, () => {}, false);

    const cards = list.sessions.map((session) => [session.name, session.card]);
    assert.deepEqual(cards, [
      ["retry-helper", "DEMO-14"],
      ["parked-docs", "DEMO-12"],
    ]);
  });

  /**
   * A research worker's card may link nothing, and its name holds no
   * card key, so its report is the only record of the note it wrote.
   * Prose that only looks like a note name must not add a row.
   */
  test("lists found notes a report names", async () => {
    const run = mkdtempSync(join(ROOT, "run-"));
    const report = `Research note written: ${join(VAULT, "RESEARCH-Retry limits.md")}\nNext, a DESIGN-Retry follow-up.md\n`;
    writeFileSync(join(run, "report-sync-research.md"), report);
    const exec = fakeExec((command, args) => (command === "herdr" ? agentList("sync-research") : findInVault(args)));

    const list = await makeArtifactReader(exec, makePlaces()).readList(run, () => {}, false);

    const rows = list.sessions[0].artifacts.map((artifact) => [artifact.kind, artifact.label, artifact.source.path]);
    assert.deepEqual(rows, [["research", "Retry limits", join(VAULT, "RESEARCH-Retry limits.md")]]);
  });

  const cardStates = [
    { name: "lists a card waiting on an answer", stage: "Active", state: WAITS_ON_ANSWER, rows: 1 },
    { name: "hides a card waiting on its worker", stage: "Active", state: { needs_owner: false, next: "WaitWorker" }, rows: 0 },
    { name: "hides a card waiting on PR review", stage: "Active", state: { needs_owner: true, next: "ReviewPr" }, rows: 0 },
    { name: "hides a Todo card", stage: "Todo", state: WAITS_ON_ANSWER, rows: 0 },
  ];
  for (const { name, stage, state, rows } of cardStates) {
    /**
     * Without this cut the list held every doc of every card, 176 rows on
     * the hub's PC. A card lists its docs only in Draft or Active and
     * while its next step is the user's, but not a pull request review.
     */
    test(name, async () => {
      const exec = fakeExec((command, args) => {
        if (command === "herdr") return agentList("demo-12-retry");
        if (command === "card") return PLAN_CARD;
        return findInVault(args);
      });

      const list = await readOnce(exec, makePlaces([], [{ key: "DEMO-12", stage, state }]));

      assert.equal(list.sessions[0].artifacts.length, rows);
    });
  }

  /**
   * A parked record may name a card that no longer exists. Its `card
   * show` fails every time, so a row for it would never go away.
   */
  test("hides a parked card the board lacks", async () => {
    const exec = fakeExec((command, args) => {
      if (command === "herdr") return agentList();
      if (command === "card") return PLAN_CARD;
      return findInVault(args);
    });

    const list = await readOnce(exec, makePlaces([{ name: "old-worker", card: "DEMO-99" }]));

    assert.deepEqual(list.sessions[0].artifacts, []);
  });

  /**
   * Many sessions share a card over its life, and each listed the same
   * file, so one plan took a row per session. It must list once, under
   * the session with the newest report, which is the one to answer.
   */
  test("lists a shared file under newest report", async () => {
    const run = mkdtempSync(join(ROOT, "run-"));
    writeFileSync(join(run, "report-demo-12-old.md"), "Plan written.\n");
    writeFileSync(join(run, "report-demo-12-new.md"), "Plan revised.\n");
    utimesSync(join(run, "report-demo-12-old.md"), new Date(2026, 0, 1), new Date(2026, 0, 1));
    utimesSync(join(run, "report-demo-12-new.md"), new Date(2026, 0, 2), new Date(2026, 0, 2));
    const exec = fakeExec((command, args) => {
      if (command === "herdr") return agentList("demo-12-old", "demo-12-new");
      if (command === "card") return PLAN_CARD;
      return findInVault(args);
    });

    const list = await makeArtifactReader(exec, makePlaces()).readList(run, () => {}, false);

    const rows = list.sessions.map((session) => [session.name, session.artifacts.length]);
    assert.deepEqual(rows, [
      ["demo-12-new", 1],
      ["demo-12-old", 0],
    ]);
  });

  /**
   * The user reviews only work still open, so a session whose card is
   * done or dropped must list nothing, even when its report names a note.
   */
  test("lists nothing for a done card", async () => {
    const run = mkdtempSync(join(ROOT, "run-"));
    writeFileSync(join(run, "report-demo-15-retry.md"), `Research note written: ${join(VAULT, "RESEARCH-Retry limits.md")}\n`);
    const exec = fakeExec((command, args) => {
      if (command === "herdr") return agentList("demo-15-retry");
      if (command === "card") return PLAN_CARD;
      return findInVault(args);
    });

    const list = await makeArtifactReader(exec, makePlaces()).readList(run, () => {}, false);

    assert.deepEqual(list.sessions[0].artifacts, []);
  });

  /** The list must not wait for its slowest card; the rows already read show first. */
  test("streams rows before a slow card ends", async () => {
    let releaseSlowCard;
    const slowCard = new Promise((resolve) => (releaseSlowCard = resolve));
    const exec = fakeExec(async (command, args) => {
      if (command === "herdr") return agentList("demo-12-retry", "demo-14-cache");
      if (command === "card" && args[1] === "DEMO-14") return slowCard.then(() => PLAN_CARD);
      if (command === "card") return PLAN_CARD;
      return findInVault(args);
    });
    let showPartial;
    const partial = new Promise((resolve) => (showPartial = resolve));
    const show = (progress) => (progress.sessionsLeft === 1 ? showPartial(progress) : undefined);

    const reading = makeArtifactReader(exec, makePlaces()).readList(RUN, show, false);
    const progress = await partial;
    releaseSlowCard();
    await reading;

    const counts = progress.list.sessions.map((session) => session.artifacts.length);
    assert.deepEqual(counts, [1, 0]);
  });

  /**
   * Sessions that share a card, and a second open, must reuse the card
   * already read without `card show`, which is what makes it fast. `r`
   * must read it again.
   */
  test("reads each card key once unless fresh", async () => {
    const cardReads = [];
    const exec = fakeExec((command, args) => {
      if (command === "herdr") return agentList("demo-12-retry", "demo-12-review");
      if (command === "card") cardReads.push(args[1]);
      return command === "card" ? PLAN_CARD : findInVault(args);
    });
    const reader = makeArtifactReader(exec, makePlaces());

    await reader.readList(RUN, () => {}, false);
    await reader.readList(RUN, () => {}, false);
    const keptReads = [...cardReads];
    await reader.readList(RUN, () => {}, true);

    assert.deepEqual(keptReads, ["DEMO-12"]);
    assert.deepEqual(cardReads, ["DEMO-12", "DEMO-12"]);
  });

  /**
   * A timeout may not repeat, so a card whose read timed out must be read
   * again on the next open. Kept, it would show a missing row until `r`.
   */
  test("retries a card that timed out", async () => {
    const timedOut = { stdout: "", stderr: "", code: 1, killed: true };
    let cardReads = 0;
    const exec = fakeExec((command, args) => {
      if (command === "herdr") return agentList("demo-12-retry");
      if (command !== "card") return findInVault(args);
      cardReads += 1;
      return cardReads === 1 ? timedOut : PLAN_CARD;
    });
    const reader = makeArtifactReader(exec, makePlaces());

    const first = await reader.readList(RUN, () => {}, false);
    const second = await reader.readList(RUN, () => {}, false);

    assert.deepEqual(first.sessions[0].artifacts[0].source, { kind: "missing", reason: "card show timed out" });
    assert.equal(second.sessions[0].artifacts[0].label, "DEMO-12 Retry uploads");
  });
});

describe("sendComment", () => {
  const target = { session: "retry-plan", fileName: "DESIGN-Retry.md", scope: { kind: "file" }, text: "looks good" };

  /**
   * The comment must reach the picked session as one argument, with
   * `--run`, so no shell splits it and `hub send` finds the run.
   */
  test("sends one argv item with --run", async () => {
    const calls = [];
    const exec = fakeExec((command, args) => {
      calls.push([command, ...args]);
      return ok("sent retry-plan\n");
    });

    await sendComment(target, RUN, exec);

    assert.equal(calls.length, 1);
    const [command, verb, session, message, flag, run] = calls[0];
    assert.deepEqual([command, verb, session, flag, run], ["hub", "send", "retry-plan", "--run", RUN]);
    assert.match(message, /^Regent: the user commented on your artifact\.\nArtifact: DESIGN-Retry\.md\n/);
  });

  /** Only `not-sent` may offer a retry. A throw may come after the send arrived, so it must read as `unsure`. */
  test("reads a throw as unsure", async () => {
    const exec = fakeExec(() => {
      throw new Error("exec gone");
    });

    const result = await sendComment(target, RUN, exec);

    assert.equal(result.outcome, "unsure");
  });
});

describe("sendDecision", () => {
  /**
   * A rejection must reach the picked session and say rejected, or that
   * agent goes on with a plan the user turned down.
   */
  test("sends the rejection to the picked session", async () => {
    const calls = [];
    const exec = fakeExec((command, args) => {
      calls.push(args);
      return ok("sent retry-plan\n");
    });

    await sendDecision({ session: "retry-plan", fileName: "DEMO-12 Retry.md", decision: "rejected" }, RUN, exec);

    const [, session, message] = calls[0];
    assert.equal(session, "retry-plan");
    assert.equal(message, "Regent: the user rejected your artifact.\nArtifact: DEMO-12 Retry.md\nDecision: rejected\nAnswer in your next report.");
  });
});
