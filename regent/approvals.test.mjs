import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import { drawApprovalScreen, makeApprovalScreen, pressApprovalKey, readPendingRequests, runApprovalCommand } from "./approvals.ts";

/** A request ID as the approval tool makes them, 64 lowercase hex digits. */
const ID = "0d4c".repeat(16);

/** A second request ID. */
const OTHER_ID = "a1c5".repeat(16);

/** The regent folder, where a started Node finds `approvals.ts`. */
const HERE = fileURLToPath(new URL("./", import.meta.url));

/** A fake terminal that records each call in order, and whose command ends as `end` says. */
function makeRecordingTerminal(end = { status: 0 }) {
  const calls = [];
  const terminal = {
    stop: () => calls.push(["stop"]),
    start: () => calls.push(["start"]),
    spawn: (...call) => {
      calls.push(["spawn", ...call]);
      return end;
    },
  };
  return { calls, terminal };
}

describe("runApprovalCommand", () => {
  /**
   * An approval writes to GitHub, so only the user may answer one. The
   * approval command reads the answer from `/dev/tty` alone, and regent
   * must not lean on that. It passes one argument, no shell and no
   * input of its own.
   */
  test("runApprovalCommand passes only the request ID", () => {
    const { calls, terminal } = makeRecordingTerminal();

    runApprovalCommand(ID, terminal);

    const spawned = calls.filter(([name]) => name === "spawn");
    assert.deepEqual(spawned, [["spawn", "pde-pr-approve", [ID], { stdio: "inherit" }]]);
  });

  /**
   * The command cannot read the user's yes or no before Pi gives the
   * terminal up. The chat stays dead when Pi does not take it back.
   */
  test("runApprovalCommand runs between stop and start", () => {
    const { calls, terminal } = makeRecordingTerminal();

    runApprovalCommand(ID, terminal);

    assert.deepEqual(calls.map(([call]) => call), ["stop", "spawn", "start"]);
  });

  /**
   * The ID comes from a file that agents can write. Text that only
   * starts as an ID, or names a flag or a path, must reach no command,
   * and the screen must stay up so the user reads the refusal.
   */
  test("runApprovalCommand refuses any other ID form", () => {
    const notIds = {
      empty: "",
      "one digit short": ID.slice(1),
      "one digit long": `${ID}0`,
      "upper case": ID.toUpperCase(),
      "a flag after": `${ID} --yes`,
      "a line after": `${ID}\n`,
      "a flag": "--help",
      "a path": `../${ID.slice(3)}`,
    };

    for (const [name, notId] of Object.entries(notIds)) {
      const { calls, terminal } = makeRecordingTerminal();

      const note = runApprovalCommand(notId, terminal);

      assert.deepEqual(calls, [], name);
      assert.equal(note, "not a request ID; nothing ran", name);
    }
  });

  /** Pi stays without its terminal when `spawn` throws and nothing takes it back, and the user can then type nothing into the chat. */
  test("runApprovalCommand restores the terminal after a throw", () => {
    const { calls, terminal } = makeRecordingTerminal();
    terminal.spawn = () => {
      throw new Error("bad argument");
    };

    assert.throws(() => runApprovalCommand(ID, terminal), /bad argument/);

    assert.deepEqual(calls, [["stop"], ["start"]]);
  });

  /**
   * Pi draws over what the command printed, so the note is all the
   * user reads of a failure. Without it a command that is not
   * installed looks the same as an answer that was saved.
   */
  test("runApprovalCommand reports only a failed run", () => {
    const ended = makeRecordingTerminal({ status: 0 });
    const failed = makeRecordingTerminal({ status: 1 });
    const killed = makeRecordingTerminal({ status: null });
    const missing = makeRecordingTerminal({ status: null, error: new Error("spawnSync pde-pr-approve ENOENT") });

    assert.equal(runApprovalCommand(ID, ended.terminal), null);
    assert.equal(runApprovalCommand(ID, failed.terminal), "pde-pr-approve exited 1");
    assert.equal(runApprovalCommand(ID, killed.terminal), "pde-pr-approve exited on a signal");
    assert.equal(runApprovalCommand(ID, missing.terminal), "pde-pr-approve did not start: spawnSync pde-pr-approve ENOENT");
  });
});

describe("ignoreInterruptsDuring", () => {
  /**
   * While the command has the terminal, Ctrl-C signals Pi too, and Node
   * handles that signal a loop turn after the command ends. Pi's
   * signal-exit listener then ends Pi when no other listener is left,
   * with the hub's running turn. The started Node stands in for Pi, with
   * a listener that acts like signal-exit, since `node --test` adds a
   * SIGINT listener of its own that would hide the bug.
   */
  test("ignoreInterruptsDuring keeps Pi alive after Ctrl-C", () => {
    const script = `
      import { ignoreInterruptsDuring, runApprovalCommand } from "./approvals.ts";
      // Acts like Pi's signal-exit, which signals the process again when it is the only listener.
      process.on("SIGINT", function endOnLoneSignal() {
        if (process.listeners("SIGINT").length > 1) return;
        process.off("SIGINT", endOnLoneSignal);
        process.kill(process.pid, "SIGINT");
      });
      const interrupt = () => {
        process.kill(process.pid, "SIGINT");
        return { status: null };
      };
      const note = await ignoreInterruptsDuring(async () => {
        const ran = runApprovalCommand("${ID}", { stop() {}, start() {}, spawn: interrupt });
        // Stands in for the hub read after each run, which passes a loop turn.
        await new Promise((resolve) => setTimeout(resolve, 10));
        return ran;
      });
      console.log(note);
    `;

    const run = spawnSync(process.execPath, ["--input-type=module", "--eval", script], { cwd: HERE, encoding: "utf8" });

    assert.equal(run.stdout, "pde-pr-approve exited on a signal\n", run.stderr);
  });
});

/** A run that printed `value` as JSON and exited 0. */
const makeJsonRun = (value) => ({ stdout: JSON.stringify(value), stderr: "", code: 0, killed: false });

/** A pending row of the `hub requests --json` reply for `id`, with `fields` in place of its own. */
const makeRow = (id, fields = {}) => ({
  ref: `A${id.slice(0, 6)}`,
  id,
  session: "demo-12-impl",
  state: "pending",
  age: "5m",
  changed: "2030-01-01T10:00:00Z",
  time_left: "3h55m",
  summary: "demo #358 merge",
  ...fields,
});

/** The request `/qa` holds for the row `makeRow(id, fields)`. */
const makeRequest = (id, fields = {}) => {
  const { ref, session, time_left, summary } = makeRow(id, fields);
  return { id, ref, summary, session, time_left };
};

/** A fake `hub` that answers every call with `run`. */
const makeHubExec = (run) => async () => run;

describe("readPendingRequests", () => {
  /**
   * `hub requests --json` also lists requests the user already
   * answered. One of those in the list would ask for an answer twice,
   * and the approval command refuses it.
   */
  test("readPendingRequests lists only pending requests", async () => {
    const rows = [
      makeRow(ID),
      makeRow("b2".repeat(32), { state: "approved", time_left: null }),
      makeRow("c3".repeat(32), { state: "running", time_left: null }),
      makeRow("d4".repeat(32), { state: "ran", time_left: null }),
      makeRow(OTHER_ID, { session: null, time_left: "47m" }),
    ];

    const read = await readPendingRequests(makeHubExec(makeJsonRun({ requests: rows, problems: [] })));

    assert.deepEqual(read, {
      requests: [makeRequest(ID), makeRequest(OTHER_ID, { session: null, time_left: "47m" })],
      problems: [],
      error: null,
    });
  });

  /** A request missing from the list with no word why would wait until it expires, since the user thinks the list is whole. */
  test("readPendingRequests reports what it left out", async () => {
    const rows = [makeRow("../x"), makeRow(ID)];
    const reply = makeJsonRun({ requests: rows, problems: ["requests: 2 files did not parse"] });

    const read = await readPendingRequests(makeHubExec(reply));

    assert.deepEqual(read.requests, [makeRequest(ID)]);
    assert.deepEqual(read.problems, ["requests: 2 files did not parse", "left out 1 with no request ID"]);
  });

  /** A read that failed must not look like an empty list, or `/qa` says nothing is pending while a merge waits on the user. */
  test("readPendingRequests says why nothing was read", async () => {
    const failed = { stdout: "", stderr: "hub: herdr is not running\n", code: 3, killed: false };
    const timedOut = { stdout: "", stderr: "", code: 1, killed: true };
    const noList = makeJsonRun({ problems: [] });

    const reads = [];
    for (const run of [failed, timedOut, noList]) {
      reads.push(await readPendingRequests(makeHubExec(run)));
    }

    assert.deepEqual(reads.map((read) => read.error), ["herdr is not running", "timed out", "bad reply: no request list"]);
    assert.deepEqual(reads.flatMap((read) => read.requests), []);
  });
});

/** Cuts at `width` with `~`, as the screen does, for text of plain letters. */
const cutAscii = (text, width) => (text.length <= width ? text : `${text.slice(0, width - 1)}~`);

/** A `/qa` screen on the first of two requests, the second from no live session. */
const makeTwoRequestScreen = () => {
  const first = makeRequest(ID, { summary: "GitHub pull request,\nmerge #358 into main, demo/app" });
  const second = makeRequest(OTHER_ID, { session: null, time_left: "47m", summary: "demo #21 edit text" });
  return makeApprovalScreen({ requests: [first, second], problems: [], error: null }, null);
};

describe("drawApprovalScreen", () => {
  /**
   * The user picks a request by its line, so each request keeps one
   * line, with its time left before its summary. A line break in a
   * summary becomes a space and a long summary is cut, so neither
   * pushes the time left or the next request away.
   */
  test("drawApprovalScreen gives each request one line", () => {
    const screen = makeTwoRequestScreen();

    const lines = drawApprovalScreen(screen, 80, cutAscii);

    assert.deepEqual(lines, [
      "Approvals 1 of 2",
      "> 3h55m GitHub pull request, merge #358~",
      "  47m   demo #21 edit text",
      "A0d4c0d from demo-12-impl",
      "j/k g/G  Enter open  r reread  ?  Esc",
    ]);
  });

  /**
   * The `>` row is how the user knows which request Enter opens. With
   * more requests than rows the list scrolls, and a `>` left on
   * another row has the user answer a request they did not pick.
   */
  test("drawApprovalScreen marks the request Enter opens", () => {
    const words = ["one", "two", "three", "four", "five"];
    const requests = words.map((word, place) => makeRequest(`${place + 1}`.repeat(64), { summary: `merge ${word}` }));
    const screen = makeApprovalScreen({ requests, problems: [], error: null }, null);
    pressApprovalKey(screen, "G");

    const lines = drawApprovalScreen(screen, 80, cutAscii);
    const opened = pressApprovalKey(screen, "enter");

    assert.deepEqual(lines.slice(0, 5), ["Approvals 5 of 5", "  3h55m merge three", "  3h55m merge four", "> 3h55m merge five", "A555555 from demo-12-impl"]);
    assert.deepEqual(opened, { kind: "open", id: requests[4].id });
  });

  /**
   * Pi stops on a line wider than the screen, and a phone has 40
   * columns. The longest lines come on the failure path, where the
   * user must still read the whole note and problem.
   */
  test("drawApprovalScreen wraps notes within 40 columns", () => {
    const note = "pde-pr-approve did not start: spawnSync pde-pr-approve ENOENT";
    const problem = "requests: 12 files did not parse, so the list may lack some";
    const request = makeRequest(ID, { session: "demo-12-implement-the-approval-screen", summary: "GitHub pull request, merge #358 into main, demo/app" });
    const screen = makeApprovalScreen({ requests: [request], problems: [problem], error: null }, note);

    const lines = drawApprovalScreen(screen, 80, cutAscii);

    const widest = Math.max(...lines.map((line) => line.length));
    const shown = lines.join(" ");
    assert.ok(widest <= 40, `widest line is ${widest}`);
    assert.ok(shown.includes(note), shown);
    assert.ok(shown.includes(problem), shown);
  });
});
