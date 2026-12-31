/**
 * Registers `/artifacts` and its yellow count, such as `· 3 art`, at the
 * end of the footer's status row, and connects the screens to the hub. It finds
 * the run folder, lists the artifacts that wait on the user's review,
 * sends a comment, an approval or a rejection to the session whose row
 * the user picked, and saves each sent decision. Start with
 * `registerArtifactViewer`.
 */
import type { ExtensionAPI, ExtensionCommandContext, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { homedir } from "node:os";
import { join } from "node:path";
import { type DecisionStore, findDecisionFile, openDecisionStore } from "./artifact-decisions.ts";
import { type ArtifactReader, findNewestChange, findVaultFolder, type ListProgress, makeArtifactReader, readArtifact } from "./artifact-source.ts";
import type { HubPlaces } from "./artifact-sessions.ts";
import { openArtifactScreen } from "./artifact-screen.ts";
import { sendComment, sendDecision } from "./artifact-send.ts";
import { type ArtifactList, countFileArtifacts, keepWaitingArtifacts, type SavedDecision, type SessionArtifacts } from "./artifacts.ts";
import type { Exec } from "./board.ts";
import { isHelpRequest, showHelp } from "./help.ts";
import { findHubNextKeep } from "./hub-next.ts";
import { ARTIFACT_STATUS_KEY, describeArtifactCount, findRunFolder } from "./status-line.ts";

/** How long the count waits after a list read ends before it reads again. */
const COUNT_GAP_MS = 30_000;

/** One count read in this many reads every card again, so a plan a card links later is counted. */
const FRESH_READ_EVERY = 10;

/**
 * The yellow count, shared by the background reads, the screen and the
 * footer. The count is worked out again from `latest` after each
 * decision, so it drops at once.
 */
interface ReviewCount {
  /** The newest whole list, before decided files are hidden, or null before one or after a failed read. */
  latest: SessionArtifacts[] | null;
  /** The number the footer shows, or null for no count. */
  shown: number | null;
  /** Shows `shown` in the footer of the session that runs now. */
  redraw(): void;
}

/** Registers the `/artifacts` command, which takes no arguments but `--help`, and the count. */
export function registerArtifactViewer(pi: ExtensionAPI): void {
  // After a reload or a new session, the old `pi.exec` throws at once.
  const exec: Exec = async (command, args, options) => {
    try {
      return await pi.exec(command, args, options);
    } catch (error) {
      return { stdout: "", stderr: String(error), code: 1, killed: false };
    }
  };
  const stateHome = process.env.XDG_STATE_HOME || join(homedir(), ".local", "state");
  // Kept for the extension's life, so a second `/artifacts` shows the cards it already read at once.
  const reader = makeArtifactReader(exec, findHubPlaces(stateHome));
  const store = openDecisionStore(findDecisionFile(stateHome));
  const count: ReviewCount = { latest: null, shown: null, redraw: () => {} };
  let vault: Promise<string | null> | null = null;
  const findVault = (): Promise<string | null> => {
    vault ??= findVaultFolder(exec).then((folder) => {
      // A failed `nobs vault path` is asked again on the next open.
      if (folder === null) vault = null;
      return folder;
    });
    return vault;
  };
  const tools: ViewerTools = { exec, reader, findVault, store, count };
  pi.registerCommand("artifacts", {
    description: "Read and comment on the artifacts that wait on your review",
    handler: async (args, ctx) => (isHelpRequest(args) ? showHelp(pi, "artifacts") : openArtifacts(ctx, tools)),
  });
  registerReviewCount(pi, tools);
}

/** What the command, the screen and the count share for the extension's life. */
interface ViewerTools {
  exec: Exec;
  reader: ArtifactReader;
  findVault(): Promise<string | null>;
  store: Promise<DecisionStore>;
  count: ReviewCount;
}

/** Returns the hub's state folder, as the hub finds it, and this pane, which is the hub's own. */
function findHubPlaces(stateHome: string): HubPlaces {
  return { stateFolder: join(stateHome, "pde", "hub"), ownPane: process.env.HERDR_PANE_ID || null };
}

/** Returns the run folder the hub's `hub next` or `HUB_RUN` names, or null. */
function findHubRun(): string | null {
  return findRunFolder(findHubNextKeep().command, process.env.HUB_RUN);
}

/** Finds the run folder and opens the list at once; the rows arrive while the user waits. */
async function openArtifacts(ctx: ExtensionCommandContext, tools: ViewerTools): Promise<void> {
  const run = findHubRun();
  if (run === null) {
    ctx.ui.notify("no hub run folder: run hub next --run DIR, or set HUB_RUN", "info");
    return;
  }
  // Started now, so the first read of a file does not wait for `nobs`.
  void tools.findVault();
  const store = await tools.store;
  // Rows decided before the newest list read are hidden, so only a decision since then has a row to mark.
  let cutoff = Date.now();
  await openArtifactScreen(ctx, {
    readList: (show, fresh) => {
      cutoff = Date.now();
      return readWaitingList(tools, store, run, cutoff, show, fresh);
    },
    load: async (artifact) =>
      artifact.source.kind === "file" ? readArtifact(artifact.source.path, await tools.findVault()) : { ok: false, message: artifact.source.reason },
    send: (target) => sendComment(target, run, tools.exec),
    decide: async (target, artifact) => {
      const result = await sendDecision(target, run, tools.exec);
      const isSent = result.outcome === "sent";
      if (!isSent) return result;
      // A doc's part pages count, so a rejected doc comes back once its agent changes any page.
      const failure = artifact.source.kind === "file" ? await store.record(artifact.source.path, target.decision, await findNewestChange(artifact)) : null;
      showReviewCount(tools.count, store);
      return failure === null ? result : { ...result, line: `${result.line}; ${failure}` };
    },
    findMark: (artifact) => {
      const saved = artifact.source.kind === "file" ? store.find(artifact.source.path) : undefined;
      if (saved === undefined) return undefined;
      return saved.at >= cutoff ? saved.decision : undefined;
    },
  });
}

/**
 * Reads the list, without the files a saved decision still covers. A
 * decision saved at `cutoff` or later hides nothing, so a row the user
 * decides while the screen is open stays in view, with its mark, until
 * the next list. The whole list also updates the yellow count.
 */
async function readWaitingList(
  tools: ViewerTools,
  store: DecisionStore,
  run: string,
  cutoff: number,
  show: (progress: ListProgress) => void,
  fresh: boolean,
): Promise<ArtifactList> {
  const findSaved = (path: string): SavedDecision | undefined => store.find(path);
  const hideDecided = (list: ArtifactList): ArtifactList => (list.ok ? { ...list, sessions: keepWaitingArtifacts(list.sessions, findSaved, cutoff) } : list);
  const list = await tools.reader.readList(run, (progress) => show({ ...progress, list: hideDecided(progress.list) }), fresh);
  tools.count.latest = list.ok ? list.sessions : null;
  showReviewCount(tools.count, store);
  return hideDecided(list);
}

/**
 * Shows the count at each session start and reads the list in the
 * background, 30 seconds after each read ends, until session shutdown.
 * The footer shows no count while it is 0 or the list cannot be read.
 */
function registerReviewCount(pi: ExtensionAPI, tools: ViewerTools): void {
  // Each session start and shutdown bumps `session`, so an older loop stops.
  let session = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  pi.on("session_start", (_event, ctx) => {
    session += 1;
    clearTimeout(timer);
    if (!ctx.hasUI) return;
    showCountStatus(ctx, tools.count);
    const mine = session;
    let reads = 0;
    const refresh = async (): Promise<void> => {
      reads += 1;
      const fresh = reads % FRESH_READ_EVERY === 0;
      const store = await tools.store;
      const run = findHubRun();
      if (run === null) {
        tools.count.latest = null;
        showReviewCount(tools.count, store);
      } else {
        await readWaitingList(tools, store, run, Date.now(), () => {}, fresh);
      }
      if (mine === session) timer = setTimeout(startRefresh, COUNT_GAP_MS);
    };
    // An unhandled rejection would reach Pi, so a throw ends this loop instead.
    const startRefresh = (): void => void refresh().catch(() => {});
    startRefresh();
  });
  pi.on("session_shutdown", () => {
    session += 1;
    clearTimeout(timer);
    // The ended session's ctx may throw, so a decision or read that ends later shows nothing.
    tools.count.redraw = () => {};
  });
}

/**
 * Shows the count in Pi's warning yellow at the end of the footer's
 * status row, as in `opus-5-5 · 08:54 · 2 unread · 3 art`, and keeps
 * that step in `count.redraw`. A count of 0 or none clears it.
 */
function showCountStatus(ctx: ExtensionContext, count: ReviewCount): void {
  count.redraw = () => {
    const text = count.shown === null ? undefined : describeArtifactCount(count.shown, (words) => ctx.ui.theme.fg("warning", words));
    ctx.ui.setStatus(ARTIFACT_STATUS_KEY, text);
  };
  count.redraw();
}

/** Works out the count from the newest list and the saved decisions, and redraws it when it changed. */
function showReviewCount(count: ReviewCount, store: DecisionStore): void {
  // No cutoff, so a decision made a moment ago already lowers the count.
  const waiting = count.latest === null ? 0 : countFileArtifacts(keepWaitingArtifacts(count.latest, (path) => store.find(path)));
  const shown = waiting === 0 ? null : waiting;
  if (shown === count.shown) return;
  count.shown = shown;
  count.redraw();
}
