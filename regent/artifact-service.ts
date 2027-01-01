/**
 * What every `/artifacts` screen needs from the hub, with no Pi import,
 * so regent's Pi screen and the OpenCode plugin list, load, send and
 * save decisions the same way. Start with `makeArtifactService`, then
 * `makeScreenDeps` for each opened screen.
 */
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { type DecisionStore, findDecisionFile, openDecisionStore } from "./artifact-decisions.ts";
import { sendComment, sendDecision } from "./artifact-send.ts";
import type { HubPlaces } from "./artifact-sessions.ts";
import { type ArtifactRead, type ArtifactReader, findNewestChange, findVaultFolder, type ListProgress, makeArtifactReader, readArtifact } from "./artifact-source.ts";
import {
  type Artifact,
  type ArtifactList,
  type CommentTarget,
  countFileArtifacts,
  type Decision,
  type DecisionTarget,
  keepWaitingArtifacts,
  type SavedDecision,
  type SendResult,
  type SessionArtifacts,
} from "./artifacts.ts";
import type { Exec } from "./exec.ts";

/** What a screen calls to list, load and send. Each gives the result the screen shows. */
export interface ScreenDeps {
  /** Lists the artifacts, calling `show` as rows arrive. `fresh` reads every card again. */
  readList(show: (progress: ListProgress) => void, fresh: boolean): Promise<unknown>;
  load(artifact: Artifact): Promise<ArtifactRead>;
  send(target: CommentTarget): Promise<SendResult>;
  /** Sends a decision on `artifact`, and saves it after a `sent` result. */
  decide(target: DecisionTarget, artifact: Artifact): Promise<SendResult>;
  /** Returns the decision the user made on an artifact since the list was read, which its row marks, or undefined. */
  findMark(artifact: Artifact): Decision | undefined;
}

/**
 * The footer count, shared by the background reads, the screen and the
 * footer. The count is worked out again from `latest` after each
 * decision, so it drops at once.
 */
export interface ReviewCount {
  /** The newest whole list, before decided files are hidden, or null before one or after a failed read. */
  latest: SessionArtifacts[] | null;
  /** The number the footer shows, or null for no count. */
  shown: number | null;
  /** Shows `shown` in the footer. */
  redraw(): void;
}

/** What the screens and the count share for the host's life. */
export interface ArtifactService {
  exec: Exec;
  reader: ArtifactReader;
  findVault(): Promise<string | null>;
  store: Promise<DecisionStore>;
  count: ReviewCount;
}

/**
 * Makes the service. `stateHome` is `XDG_STATE_HOME` or
 * `~/.local/state`, and `ownPane` is the hub's own Herdr pane, which the
 * list leaves out. Both harnesses keep decisions in the same file, so a
 * choice made in one hides the row in the other.
 */
export function makeArtifactService(exec: Exec, stateHome: string, ownPane: string | null): ArtifactService {
  const places: HubPlaces = { stateFolder: join(stateHome, "pde", "hub"), ownPane };
  let vault: Promise<string | null> | null = null;
  const findVault = (): Promise<string | null> => {
    vault ??= findVaultFolder(exec).then((folder) => {
      // A failed `nobs vault path` is asked again on the next open.
      if (folder === null) vault = null;
      return folder;
    });
    return vault;
  };
  return {
    exec,
    // Kept for the host's life, so a second `/artifacts` shows the cards it already read at once.
    reader: makeArtifactReader(exec, places),
    findVault,
    store: openDecisionStore(findDecisionFile(stateHome)),
    count: { latest: null, shown: null, redraw: () => {} },
  };
}

/** Returns what one opened screen calls, for the hub's run folder `run`. */
export async function makeScreenDeps(service: ArtifactService, run: string): Promise<ScreenDeps> {
  // Started now, so the first read of a file does not wait for `nobs`.
  void service.findVault();
  const store = await service.store;
  // Rows decided before the newest list read are hidden, so only a decision since then has a row to mark.
  let cutoff = Date.now();
  return {
    readList: (show, fresh) => {
      cutoff = Date.now();
      return readWaitingList(service, store, run, cutoff, show, fresh);
    },
    load: async (artifact) =>
      artifact.source.kind === "file" ? readArtifact(artifact.source.path, await service.findVault()) : { ok: false, message: artifact.source.reason },
    send: (target) => sendComment(target, run, service.exec),
    decide: async (target, artifact) => {
      const result = await sendDecision(target, run, service.exec);
      if (result.outcome !== "sent") return result;
      // A doc's part pages count, so a rejected doc comes back once its agent changes any page.
      const failure = artifact.source.kind === "file" ? await store.record(artifact.source.path, target.decision, await findNewestChange(artifact)) : null;
      showReviewCount(service.count, store);
      return failure === null ? result : { ...result, line: `${result.line}; ${failure}` };
    },
    findMark: (artifact) => {
      const saved = artifact.source.kind === "file" ? store.find(artifact.source.path) : undefined;
      if (saved === undefined) return undefined;
      return saved.at >= cutoff ? saved.decision : undefined;
    },
  };
}

/**
 * Reads the list, without the files a saved decision still covers. A
 * decision saved at `cutoff` or later hides nothing, so a row the user
 * decides while the screen is open stays in view, with its mark, until
 * the next list. The whole list also updates the count.
 */
export async function readWaitingList(
  service: ArtifactService,
  store: DecisionStore,
  run: string,
  cutoff: number,
  show: (progress: ListProgress) => void,
  fresh: boolean,
): Promise<ArtifactList> {
  // Another hub may have decided since, as a hub beside an auto run's hub does.
  await store.reload();
  const findSaved = (path: string): SavedDecision | undefined => store.find(path);
  const hideDecided = (list: ArtifactList): ArtifactList => (list.ok ? { ...list, sessions: keepWaitingArtifacts(list.sessions, findSaved, cutoff) } : list);
  const list = await service.reader.readList(run, (progress) => show({ ...progress, list: hideDecided(progress.list) }), fresh);
  service.count.latest = list.ok ? list.sessions : null;
  showReviewCount(service.count, store);
  return hideDecided(list);
}

/**
 * Returns the run folder when this pane is its hub, or null. Workers get
 * `HUB_RUN` too, so the pane must match the one `.recorded-hub.json`
 * names, which `hub next` writes, such as `{"pane_id": "w1:p2"}`.
 */
export async function findHubRun(run: string | undefined, pane: string | undefined): Promise<string | null> {
  if (!run || !pane) return null;
  try {
    const recorded: unknown = JSON.parse(await readFile(join(run, ".recorded-hub.json"), "utf8"));
    const isHub = typeof recorded === "object" && recorded !== null && (recorded as Record<string, unknown>)["pane_id"] === pane;
    return isHub ? run : null;
  } catch {
    return null;
  }
}

/**
 * Reads the whole list for the count alone, or clears the count when
 * `run` is null. `fresh` reads every card again.
 */
export async function refreshReviewCount(service: ArtifactService, run: string | null, fresh: boolean): Promise<void> {
  const store = await service.store;
  if (run === null) {
    service.count.latest = null;
    showReviewCount(service.count, store);
    return;
  }
  await readWaitingList(service, store, run, Date.now(), () => {}, fresh);
}

/** Works out the count from the newest list and the saved decisions, and redraws it when it changed. */
export function showReviewCount(count: ReviewCount, store: DecisionStore): void {
  // No cutoff, so a decision made a moment ago already lowers the count.
  const waiting = count.latest === null ? 0 : countFileArtifacts(keepWaitingArtifacts(count.latest, (path) => store.find(path)));
  const shown = waiting === 0 ? null : waiting;
  if (shown === count.shown) return;
  count.shown = shown;
  count.redraw();
}
