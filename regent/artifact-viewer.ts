/**
 * Registers `/artifacts`, its yellow count (`· 3 art`) in the footer's
 * status row, and the hub prompt line pointing readable text to
 * `hub artifacts add`. Connects the screens to `hub artifacts`, `hub send`
 * and the hub's own Pi chat. Start with `registerArtifactViewer`.
 */
import type { ExtensionAPI, ExtensionCommandContext, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { openArtifactScreen } from "./artifact-screen.ts";
import { type DeliverToHub, isOwnHubSession, sendComment, sendDecision } from "./artifact-send.ts";
import { findNewestChange, readArtifact, readArtifactList, saveArtifactDecision } from "./artifact-source.ts";
import {
  applyLocalDecision,
  type ArtifactList,
  countFileArtifacts,
  type Decision,
  keepWaitingArtifacts,
  type SessionArtifacts,
} from "./artifacts.ts";
import type { Exec } from "./board.ts";
import { isHelpRequest, showHelp } from "./help.ts";
import { findHubNextKeep } from "./hub-next.ts";
import { ARTIFACT_STATUS_KEY, describeArtifactCount, findRunFolder } from "./status-line.ts";

/** How long the count waits after a list read ends before reading again. */
const COUNT_GAP_MS = 30_000;

/** Prompt line injected into the hub so reading text of 15 lines or more goes to `/artifacts` and short text stays inline. */
const ARTIFACTS_PROMPT_LINE =
  "For text of 15 lines or more that the user should read or approve — a plan, code diff, PR text, card, design doc, research note or other file — " +
  "add it to /artifacts with `hub artifacts add <file>` (or pipe text to `hub artifacts add - --title \"<title>\" --kind <kind>`) and name its title " +
  "instead of telling them to open it with nvim, n p or n c. Keep text under 15 lines inline in chat, quoting every changed line in `>` lines for approval.";

/**
 * The yellow count shared by the background reads, the screen and the
 * footer. Decisions update `latest` in place so the count drops at once.
 */
interface ReviewCount {
  /** The newest waiting list before local decisions, or null before a read or after failure. */
  latest: SessionArtifacts[] | null;
  /** The running hub's own Herdr agent name from `hub artifacts --json`, or null. */
  ownSession: string | null;
  /** The number the footer shows, or null for no count. */
  shown: number | null;
  /** Draws `shown` in the footer of the running session. */
  redraw(): void;
}

/** Registers `/artifacts`, its footer count and the hub prompt line. */
export function registerArtifactViewer(pi: ExtensionAPI): void {
  // After a reload or a new session, the old `pi.exec` throws at once.
  const exec: Exec = async (command, args, options) => {
    try {
      return await pi.exec(command, args, options);
    } catch (error) {
      return { stdout: "", stderr: String(error), code: 1, killed: false };
    }
  };
  const deliverToHub: DeliverToHub = (text) => {
    pi.sendUserMessage(text, { deliverAs: "followUp" });
  };
  const count: ReviewCount = { latest: null, ownSession: null, shown: null, redraw: () => {} };
  const tools: ViewerTools = { exec, deliverToHub, count };
  pi.registerCommand("artifacts", {
    description: "Read and comment on the artifacts that wait on your review",
    handler: async (args, ctx) => (isHelpRequest(args) ? showHelp(pi, "artifacts") : openArtifacts(ctx, tools)),
  });
  pi.on("before_agent_start", (event) => ({
    systemPrompt: `${event.systemPrompt}\n\n${ARTIFACTS_PROMPT_LINE}`,
  }));
  registerReviewCount(pi, tools);
}

/** What the command, the screen and the count share for the extension's life. */
interface ViewerTools {
  exec: Exec;
  deliverToHub: DeliverToHub;
  count: ReviewCount;
}

/** Returns the run folder the hub's `hub next` or `HUB_RUN` names, or null. */
function findHubRun(): string | null {
  return findRunFolder(findHubNextKeep().command, process.env.HUB_RUN);
}

/** Opens the `/artifacts` overlay and reads waiting artifacts from `hub artifacts`. */
async function openArtifacts(ctx: ExtensionCommandContext, tools: ViewerTools): Promise<void> {
  // Rows decided while this screen stays open keep their mark until the next open or reload.
  let cutoff = Date.now();
  const localMarks = new Map<string, Decision>();
  await openArtifactScreen(ctx, {
    readList: () => {
      cutoff = Date.now();
      localMarks.clear();
      return readWaitingList(tools, cutoff);
    },
    load: async (artifact) =>
      artifact.source.kind === "file"
        ? readArtifact(artifact.source.path)
        : { ok: false, message: artifact.source.reason },
    send: (target) => sendComment(target, tools.count.ownSession, findHubRun(), tools.exec, tools.deliverToHub),
    decide: async (target, artifact) => {
      const result = await sendDecision(target, tools.count.ownSession, findHubRun(), tools.exec, tools.deliverToHub);
      if (result.outcome !== "sent") return result;
      const modified = artifact.source.kind === "file" ? await findNewestChange(artifact) : null;
      const failure = await saveArtifactDecision(tools.exec, artifact.id, target.decision, modified);
      if (failure === null) {
        localMarks.set(artifact.id, target.decision);
        if (tools.count.latest !== null) {
          tools.count.latest = applyLocalDecision(tools.count.latest, artifact.id, {
            decision: target.decision,
            at: Date.now(),
            modified,
          });
          showReviewCount(tools.count);
        }
      }
      return failure === null ? result : { ...result, line: `${result.line}; ${failure}` };
    },
    findMark: (artifact) => {
      const local = localMarks.get(artifact.id);
      if (local !== undefined) return local;
      if (artifact.decision === null) return undefined;
      return artifact.decision.at >= cutoff ? artifact.decision.decision : undefined;
    },
    isOwnHub: (session) => isOwnHubSession(session, tools.count.ownSession),
  });
}

/**
 * Reads waiting artifacts from `hub artifacts --json`, updates the footer
 * count and own hub name, and returns items waiting or decided since `cutoff`.
 */
async function readWaitingList(tools: ViewerTools, cutoff: number): Promise<ArtifactList> {
  const list = await readArtifactList(tools.exec);
  if (list.ok) {
    tools.count.ownSession = list.ownSession;
    tools.count.latest = list.sessions;
  } else {
    tools.count.latest = null;
  }
  showReviewCount(tools.count);
  return list.ok ? { ...list, sessions: keepWaitingArtifacts(list.sessions, cutoff) } : list;
}

/**
 * Shows the count at each session start and reads `hub artifacts --json`
 * every 30 seconds until session shutdown. Hides the count while 0 or unread.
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
    const refresh = async (): Promise<void> => {
      await readWaitingList(tools, Date.now());
      if (mine === session) timer = setTimeout(startRefresh, COUNT_GAP_MS);
    };
    // An unhandled rejection would reach Pi, so a throw ends this loop instead.
    const startRefresh = (): void => void refresh().catch(() => {});
    startRefresh();
  });
  pi.on("session_shutdown", () => {
    session += 1;
    clearTimeout(timer);
    // The ended session's ctx may throw, so a read ending later shows nothing.
    tools.count.redraw = () => {};
  });
}

/** Shows the count in Pi's warning yellow at the end of the footer's status row. */
function showCountStatus(ctx: ExtensionContext, count: ReviewCount): void {
  count.redraw = () => {
    const text =
      count.shown === null
        ? undefined
        : describeArtifactCount(count.shown, (words) => ctx.ui.theme.fg("warning", words));
    ctx.ui.setStatus(ARTIFACT_STATUS_KEY, text);
  };
  count.redraw();
}

/** Recomputes the yellow count from `latest` and redraws it when changed. */
function showReviewCount(count: ReviewCount): void {
  const waiting = count.latest === null ? 0 : countFileArtifacts(keepWaitingArtifacts(count.latest));
  const shown = waiting === 0 ? null : waiting;
  if (shown === count.shown) return;
  count.shown = shown;
  count.redraw();
}
