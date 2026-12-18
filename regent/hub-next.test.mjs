import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, test } from "node:test";
import {
  findHubNextKeep,
  handleHubNextExit,
  keepHubNext,
  registerHubNext,
  runsHubNext,
  sendHubNews,
  startHubNext,
  stopHubNext,
} from "./hub-next.ts";

/** The command the hub runs, with its run folder written out. */
const COMMAND = 'hub next --run "/srv/hub/herdr-hub.Ab12"';

/** The line `hub next` prints when a newer one claims the run. */
const REPLACED = "replaced by a newer hub next";

/** The second line `hub` adds to its output when the hub's pane has no name. */
const PANE_WARNING = "hub pane has no name -> herdr agent rename w1 NAME";

/** The refusal for a command that runs more than `hub next`. */
const RUN_ALONE = "run hub next alone, with no other command on the line";

/** A made-up `.env` line, built from pieces as the secret samples are. */
const ENV_LINE = "DEMO_TOKEN=" + "fake-token-" + "0123456789";

/** A fake `setpriv` that logs its arguments, drops `--pdeathsig TERM` and runs the rest. */
const FAKE_SETPRIV = `#!/bin/sh
printf '%s\\n' "$@" > "$(dirname "$0")/setpriv.log"
shift 2
exec "$@"
`;

/** A fake `hub` that logs its session file and arguments, then acts as FAKE_HUB_MODE says. */
const FAKE_HUB = `#!/bin/sh
printf '%s\\n' "$PI_SESSION_FILE" "$@" > "$(dirname "$0")/hub.log"
case "$FAKE_HUB_MODE" in
  wait) exec sleep 60 ;;
  empty) exit 0 ;;
  fail) printf 'usage: hub next\\nno run folder /x\\n' >&2; exit 1 ;;
  *) printf '%s\\n' "$FAKE_HUB_MODE" ;;
esac
`;

/** Sets an environment variable for one test; a child copies it when it starts. */
function setEnv(t, name, value) {
  const old = process.env[name];
  process.env[name] = value;
  t.after(() => {
    if (old === undefined) delete process.env[name];
    else process.env[name] = old;
  });
}

/** Holds every test's folders. Removed after the last test, once each keep's children have exited. */
const TEMP_ROOT = mkdtempSync(join(tmpdir(), "hub-next-"));
// The retries cover a child a test killed itself, which may still be ending.
after(() => rmSync(TEMP_ROOT, { recursive: true, force: true, maxRetries: 5 }));

/** A new empty folder under TEMP_ROOT. */
const makeTempDir = () => mkdtempSync(join(TEMP_ROOT, "test-"));

/** Puts the fake `setpriv` and `hub` first on PATH and returns their folder, which holds their logs. */
function useFakeHub(t, mode) {
  const bin = makeTempDir();
  writeFileSync(join(bin, "setpriv"), FAKE_SETPRIV, { mode: 0o755 });
  writeFileSync(join(bin, "hub"), FAKE_HUB, { mode: 0o755 });
  setEnv(t, "PATH", `${bin}:${process.env.PATH}`);
  setEnv(t, "FAKE_HUB_MODE", mode);
  return bin;
}

/** The lines a fake wrote to `<name>.log` in `bin`. */
const readLog = (bin, name) => readFileSync(join(bin, `${name}.log`), "utf8").trimEnd().split("\n");

/** A stand-in child that has already exited, which `stopHubNext` can still kill. */
const makeEndedChild = () => ({ exitCode: 0, signalCode: null, kill: () => false });

/** Stops the keep's children and resolves once each real one has exited, so no child writes in a removed folder. */
async function stopChildren(keep) {
  const running = [...keep.children].filter((child) => child.exitCode === null && child.signalCode === null);
  const exits = running.map((child) => once(child, "exit"));
  stopHubNext(keep);
  await Promise.all(exits);
}

/** Three restarts from just now, so the next empty exit gives up. */
const makeFullRestartTimes = () => [Date.now(), Date.now(), Date.now()];

/** A fresh keep, as `findHubNextKeep` makes it, whose sender adds each line to `sent`. Its children stop after the test. */
function makeKeep(t, fields = {}) {
  const sent = [];
  const keep = {
    command: null,
    children: new Set(),
    newest: null,
    pending: [],
    deliver: (line) => sent.push(line),
    compacting: false,
    restartTimes: [],
    sessionFile: null,
    ...fields,
  };
  t.after(() => stopChildren(keep));
  return { keep, sent };
}

/** Resolves with the next line the keep's sender gets. */
const waitForLine = (keep) => new Promise((resolve) => (keep.deliver = resolve));

/** Empties this process's keep, as a fresh Pi has it. Its children stop after the test. */
function resetKeep(t) {
  const keep = findHubNextKeep();
  Object.assign(keep, {
    command: null,
    children: new Set(),
    newest: null,
    pending: [],
    deliver: null,
    compacting: false,
    restartTimes: [],
    sessionFile: null,
  });
  t.after(() => stopChildren(keep));
  return keep;
}

/** A stand-in for one extension copy's `pi`, which keeps each handler by event name and each news line sent. */
function makeFakePi() {
  const handlers = new Map();
  const sent = [];
  return {
    handlers,
    sent,
    on: (name, handler) => handlers.set(name, handler),
    sendMessage: (message) => sent.push(message.content),
  };
}

/** A context whose session file is `sessionFile` and whose idle state `isIdle` reads. */
const makeContext = (sessionFile, isIdle = () => true) => ({ sessionManager: { getSessionFile: () => sessionFile }, isIdle });

/** Loads a new extension copy on the shared keep and starts its session, as Pi does, with Pi idle as `isIdle` says. */
function loadCopy(reason, sessionFile = "/s/1.jsonl", isIdle = () => true) {
  const pi = makeFakePi();
  registerHubNext(pi);
  pi.handlers.get("session_start")({ reason }, makeContext(sessionFile, isIdle));
  return pi;
}

/** Ends a copy's session, as Pi does before `/reload`, `/new` or `/quit`. */
const endCopy = (pi, reason) => pi.handlers.get("session_shutdown")({ reason }, makeContext("/s/1.jsonl"));

/** Ends a stand-in newest child of the keep with `content` as its line. */
function endChildWithLine(keep, content) {
  const child = makeEndedChild();
  keep.children.add(child);
  keep.newest = child;
  handleHubNextExit(keep, child, { kind: "line", content });
}

describe("keepHubNext", () => {
  /**
   * The hub's turn must end at once, or it never hears news while it waits.
   * Earlier restarts must not count, or a rerun after a give-up gives up again.
   * A new hub's handoff tells it to run `hub next --start-reviews`.
   */
  test("starts afresh and returns at once", (t) => {
    useFakeHub(t, "wait");

    for (const command of [COMMAND, "hub next --start-reviews --run /x"]) {
      const { keep } = makeKeep(t, { restartTimes: makeFullRestartTimes() });

      const result = keepHubNext(command, keep, "/s/1.jsonl");

      assert.equal(result.content[0].text, "hub next runs in the background; its line will start your next turn", command);
      assert.equal(keep.command, command, command);
      assert.equal(keep.children.size, 1, command);
      assert.deepEqual(keep.restartTimes, [], command);
    }
  });

  /**
   * regent runs only `hub next` and the options it knows, since a shell around
   * it would hold the turn or lose the wake-up.
   */
  test("refuses hub next with anything extra", (t) => {
    useFakeHub(t, "wait");
    const { keep } = makeKeep(t);

    for (const command of ["cd /x && hub next", "hub next &", "hub next | cat", "hub next --help"]) {
      assert.throws(() => keepHubNext(command, keep, null), { message: RUN_ALONE }, command);
    }
    assert.equal(keep.children.size, 0);
  });

  /** With no shell, `hub` would get `$HUB_RUN` or `~` as they are and watch no run. */
  test("asks for the run folder written out", (t) => {
    useFakeHub(t, "wait");
    const { keep } = makeKeep(t);

    for (const command of ['hub next --run "$HUB_RUN"', "hub next --run ~/.local/state/herdr-hub.Ab12"]) {
      assert.throws(() => keepHubNext(command, keep, null), { message: /^write the run folder out in full/ }, command);
    }
    assert.equal(keep.children.size, 0);
  });
});

describe("runsHubNext", () => {
  /** A miss holds the hub's turn in bash, and a false find refuses a command that should run. */
  test("finds hub next only where it runs", () => {
    const rows = [
      ["plain", "hub next --run /x", true],
      ["after &&", "cd /x && hub next", true],
      ["quoted search", "rg 'hub next' file", false],
      ["message", 'hub send w "run hub next"', false],
      ["quoted command", 'hub send w "stop; hub next"', false],
      ["later word", "card note X hub next running", false],
      ["heredoc body", "cat > h.md <<'EOF'\nhub next --run /x\nEOF", false],
    ];

    for (const [name, command, expected] of rows) {
      assert.equal(runsHubNext(command), expected, name);
    }
  });
});

describe("startHubNext", () => {
  /**
   * Through a shell, only the shell would end when Pi dies, and a folder with a
   * space would split. Without the session file, `hub status` follows the old session.
   */
  test("runs hub under setpriv with session file", { timeout: 10_000 }, async (t) => {
    const bin = useFakeHub(t, "news from demo-118-build");
    const { keep } = makeKeep(t, { command: 'hub next --run "/srv/hub/run folder"' });
    const line = waitForLine(keep);

    startHubNext(keep, "/s/1.jsonl");

    assert.equal(await line, "news from demo-118-build");
    assert.deepEqual(readLog(bin, "setpriv"), ["--pdeathsig", "TERM", "hub", "next", "--run", "/srv/hub/run folder"]);
    assert.deepEqual(readLog(bin, "hub"), ["/s/1.jsonl", "next", "--run", "/srv/hub/run folder"]);
  });

  /**
   * A later `/new` in the old hub must not take the run back from the hub that
   * replaced it, even when `hub` adds its pane warning to the replaced line.
   */
  test("forgets command when another hub replaces it", { timeout: 10_000 }, async (t) => {
    useFakeHub(t, REPLACED);

    for (const output of [REPLACED, `${REPLACED}\n${PANE_WARNING}`]) {
      process.env.FAKE_HUB_MODE = output;
      const { keep } = makeKeep(t, { command: COMMAND });
      const line = waitForLine(keep);

      startHubNext(keep, null);

      assert.equal(await line, REPLACED, output);
      assert.equal(keep.command, null, output);
    }
  });

  /** A hub left asleep with no word of why never wakes. Used-up restarts make the first failure give up. */
  test("sends an error when setpriv is missing", { timeout: 10_000 }, async (t) => {
    setEnv(t, "PATH", makeTempDir());
    const { keep } = makeKeep(t, { command: COMMAND, restartTimes: makeFullRestartTimes() });
    const line = waitForLine(keep);

    startHubNext(keep, null);

    assert.equal(
      await line,
      "hub next stopped with no news after 3 restarts in a minute (spawn setpriv ENOENT); check hub status, then run hub next again",
    );
  });

  /** A hub woken with only "check hub status" cannot tell a bad run folder from a crash. */
  test("gives up with hub's last error line", { timeout: 10_000 }, async (t) => {
    useFakeHub(t, "fail");
    const { keep } = makeKeep(t, { command: COMMAND, restartTimes: makeFullRestartTimes() });
    const line = waitForLine(keep);

    startHubNext(keep, null);

    assert.equal(
      await line,
      "hub next stopped with no news after 3 restarts in a minute (no run folder /x); check hub status, then run hub next again",
    );
  });
});

describe("handleHubNextExit", () => {
  /** News from any child must reach the hub, and an older child's end must not restart or wake it. */
  test("sends or drops each child's line", (t) => {
    const rows = [
      ["newest news", true, { kind: "line", content: "news" }, ["news"]],
      ["newest replaced", true, { kind: "replaced" }, [REPLACED]],
      ["older news", false, { kind: "line", content: "news" }, ["news"]],
      ["older replaced", false, { kind: "replaced" }, []],
      ["older empty", false, { kind: "empty" }, []],
    ];

    for (const [name, isNewest, exit, expected] of rows) {
      const child = makeEndedChild();
      const other = makeEndedChild();
      // Used-up restarts turn a wrong restart into a line the assertion sees.
      const { keep, sent } = makeKeep(t, {
        command: COMMAND,
        children: new Set([child, other]),
        newest: isNewest ? child : other,
        restartTimes: makeFullRestartTimes(),
      });

      handleHubNextExit(keep, child, exit);

      assert.deepEqual(sent, expected, name);
    }
  });

  /**
   * Restarts older than a minute no longer count, so a quiet hub keeps waiting.
   * Without the session file, the restarted `hub status` follows the old session.
   */
  test("restarts with session file after restarts expire", { timeout: 10_000 }, async (t) => {
    const bin = useFakeHub(t, "news after restart");
    const child = makeEndedChild();
    const minuteAgo = Date.now() - 61_000;
    const { keep } = makeKeep(t, {
      command: COMMAND,
      children: new Set([child]),
      newest: child,
      restartTimes: [minuteAgo, minuteAgo, minuteAgo],
      sessionFile: "/s/1.jsonl",
    });
    const line = waitForLine(keep);

    handleHubNextExit(keep, child, { kind: "empty" });

    assert.equal(await line, "news after restart");
    assert.equal(readLog(bin, "hub")[0], "/s/1.jsonl");
  });

  /** A `hub next` that keeps failing must wake the hub with an error, not loop or sleep. */
  test("sends error after three restarts", (t) => {
    useFakeHub(t, "wait");
    const child = makeEndedChild();
    const { keep, sent } = makeKeep(t, {
      command: COMMAND,
      children: new Set([child]),
      newest: child,
      restartTimes: makeFullRestartTimes(),
    });

    handleHubNextExit(keep, child, { kind: "empty" });

    assert.deepEqual(sent, [
      "hub next stopped with no news after 3 restarts in a minute; check hub status, then run hub next again",
    ]);
    assert.equal(keep.children.size, 0);
  });
});

describe("sendHubNews", () => {
  /** News can quote command output, so a secret must not reach the session file or the model. */
  test("masks news and wakes Pi", () => {
    const calls = [];
    const pi = { sendMessage: (message, options) => calls.push([message, options]) };

    sendHubNews(pi, `news ${ENV_LINE}`);

    assert.deepEqual(calls, [
      [
        { customType: "hub-news", content: "news DEMO_TOKEN=[redacted]", display: true },
        { triggerTurn: true, deliverAs: "followUp" },
      ],
    ]);
  });
});

describe("registerHubNext", () => {
  /** After `/reload` the old copy's `pi` is gone, so news must go through the new one. */
  test("sends lines through the live copy", (t) => {
    const keep = resetKeep(t);
    const oldCopy = loadCopy("startup");
    endCopy(oldCopy, "reload");
    const newCopy = loadCopy("reload");

    endChildWithLine(keep, "news");

    assert.deepEqual(oldCopy.sent, []);
    assert.deepEqual(newCopy.sent, ["news"]);
  });

  /** A replaced copy's `sendMessage` throws; the line must wait for the next copy, not vanish. */
  test("holds lines a stale copy cannot send", (t) => {
    const keep = resetKeep(t);
    const staleCopy = loadCopy("startup");
    staleCopy.sendMessage = () => {
      throw new Error("stale extension context");
    };

    endChildWithLine(keep, "news");
    const liveCopy = loadCopy("reload");

    assert.deepEqual(liveCopy.sent, ["news"]);
    assert.deepEqual(keep.pending, []);
  });

  /** `hub` must record the new session file, or `hub status` follows the old session. */
  test("starts newer child on a new session", (t) => {
    useFakeHub(t, "wait");
    const keep = resetKeep(t);
    const oldCopy = loadCopy("startup");
    keepHubNext(COMMAND, keep, "/s/1.jsonl");
    const first = keep.newest;

    endCopy(oldCopy, "new");
    loadCopy("new", "/s/2.jsonl");

    assert.notEqual(keep.newest, first);
    assert.equal(keep.children.size, 2);
    assert.equal(keep.sessionFile, "/s/2.jsonl");
  });

  /** A reload changes no session file, so the waiting child must go on waiting. */
  test("keeps the same child on reload", (t) => {
    useFakeHub(t, "wait");
    const keep = resetKeep(t);
    const oldCopy = loadCopy("startup");
    keepHubNext(COMMAND, keep, "/s/1.jsonl");
    const child = keep.newest;

    endCopy(oldCopy, "reload");
    loadCopy("reload");

    assert.equal(keep.newest, child);
    assert.equal(keep.children.size, 1);
    assert.equal(child.killed, false);
  });

  /** Pi leaves children running after `/quit`, so regent must stop them. */
  test("stops every child on quit", (t) => {
    useFakeHub(t, "wait");
    const keep = resetKeep(t);
    const copy = loadCopy("startup");
    keepHubNext(COMMAND, keep, "/s/1.jsonl");
    keepHubNext(COMMAND, keep, "/s/1.jsonl");
    const children = [...keep.children];

    endCopy(copy, "quit");

    assert.equal(keep.children.size, 0);
    assert.ok(children.every((child) => child.killed));
  });

  /**
   * Pi drops a line it queued during a turn on Esc or `/new`, after `hub` has
   * recorded it as delivered, so news waits until Pi is idle.
   */
  test("holds news until Pi is idle", (t) => {
    t.mock.timers.enable({ apis: ["setInterval"] });
    const keep = resetKeep(t);
    let idle = false;
    const copy = loadCopy("startup", "/s/1.jsonl", () => idle);

    endChildWithLine(keep, "news");
    t.mock.timers.tick(250);
    const sentWhileBusy = [...copy.sent];
    idle = true;
    t.mock.timers.tick(250);

    assert.deepEqual(sentWhileBusy, []);
    assert.deepEqual(copy.sent, ["news"]);
  });

  /**
   * News that arrives during a compaction goes out once Pi is idle, since a turn
   * started earlier would run on the whole context. A failed or cancelled
   * compaction ends the hold too.
   */
  test("holds news until idle after compaction", (t) => {
    t.mock.timers.enable({ apis: ["setInterval"] });

    for (const endEvent of ["session_compact", "session_compact_failed"]) {
      const keep = resetKeep(t);
      let idle = false;
      const ctx = makeContext("/s/1.jsonl", () => idle);
      const copy = loadCopy("startup");

      copy.handlers.get("session_before_compact")({}, ctx);
      endChildWithLine(keep, "news");
      copy.handlers.get(endEvent)({}, ctx);
      t.mock.timers.tick(250);
      const sentWhileBusy = [...copy.sent];
      idle = true;
      t.mock.timers.tick(250);

      assert.deepEqual(sentWhileBusy, [], endEvent);
      assert.deepEqual(copy.sent, ["news"], endEvent);
    }
  });

  /** A switch during a compaction gets no compaction end in the new copy, so the hold must not outlive it. */
  test("lets held news go on session start", (t) => {
    const keep = resetKeep(t);
    const oldCopy = loadCopy("startup");
    oldCopy.handlers.get("session_before_compact")({}, makeContext("/s/1.jsonl"));
    endCopy(oldCopy, "new");
    const newCopy = loadCopy("new", "/s/2.jsonl");

    endChildWithLine(keep, "news");

    assert.deepEqual(newCopy.sent, ["news"]);
  });
});
