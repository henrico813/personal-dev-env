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
import { openArtifactScreen } from "./artifact-screen.ts";
import { type ArtifactService, makeArtifactService, makeScreenDeps, type ReviewCount, refreshReviewCount } from "./artifact-service.ts";
import type { Exec } from "./exec.ts";
import { isHelpRequest, showHelp } from "./help.ts";
import { findHubNextKeep } from "./hub-next.ts";
import { ARTIFACT_STATUS_KEY, describeArtifactCount, findRunFolder } from "./status-line.ts";

/** How long the count waits after a list read ends before it reads again. */
const COUNT_GAP_MS = 30_000;

/** One count read in this many reads every card again, so a plan a card links later is counted. */
const FRESH_READ_EVERY = 10;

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
  const service = makeArtifactService(exec, stateHome, process.env.HERDR_PANE_ID || null);
  pi.registerCommand("artifacts", {
    description: "Read and comment on the artifacts that wait on your review",
    handler: async (args, ctx) => (isHelpRequest(args) ? showHelp(pi, "artifacts") : openArtifacts(ctx, service)),
  });
  registerReviewCount(pi, service);
}

/** Returns the run folder the hub's `hub next` or `HUB_RUN` names, or null. */
function findHubRun(): string | null {
  return findRunFolder(findHubNextKeep().command, process.env.HUB_RUN);
}

/** Finds the run folder and opens the list at once; the rows arrive while the user waits. */
async function openArtifacts(ctx: ExtensionCommandContext, service: ArtifactService): Promise<void> {
  const run = findHubRun();
  if (run === null) {
    ctx.ui.notify("no hub run folder: run hub next --run DIR, or set HUB_RUN", "info");
    return;
  }
  await openArtifactScreen(ctx, await makeScreenDeps(service, run));
}

/**
 * Shows the count at each session start and reads the list in the
 * background, 30 seconds after each read ends, until session shutdown.
 * The footer shows no count while it is 0 or the list cannot be read.
 */
function registerReviewCount(pi: ExtensionAPI, service: ArtifactService): void {
  // Each session start and shutdown bumps `session`, so an older loop stops.
  let session = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  pi.on("session_start", (_event, ctx) => {
    session += 1;
    clearTimeout(timer);
    if (!ctx.hasUI) return;
    showCountStatus(ctx, service.count);
    const mine = session;
    let reads = 0;
    const refresh = async (): Promise<void> => {
      reads += 1;
      const fresh = reads % FRESH_READ_EVERY === 0;
      await refreshReviewCount(service, findHubRun(), fresh);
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
    service.count.redraw = () => {};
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
