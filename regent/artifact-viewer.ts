/**
 * Registers `/artifacts` and connects its screens to the hub. It finds
 * the run folder, lists each session's artifacts, and sends a comment,
 * an approval or a rejection to the session whose row the user picked.
 * Start with `registerArtifactViewer`.
 */
import type { ExtensionAPI, ExtensionCommandContext } from "@earendil-works/pi-coding-agent";
import { homedir } from "node:os";
import { join } from "node:path";
import { type ArtifactReader, findVaultFolder, makeArtifactReader, readArtifact } from "./artifact-source.ts";
import type { HubPlaces } from "./artifact-sessions.ts";
import { openArtifactScreen } from "./artifact-screen.ts";
import { sendComment, sendDecision } from "./artifact-send.ts";
import type { Decision } from "./artifacts.ts";
import type { Exec } from "./board.ts";
import { isHelpRequest, showHelp } from "./help.ts";
import { findHubNextKeep } from "./hub-next.ts";
import { findRunFolder } from "./status-line.ts";

/** Registers the `/artifacts` command. It takes no arguments but `--help`. */
export function registerArtifactViewer(pi: ExtensionAPI): void {
  // After a reload or a new session, the old `pi.exec` throws at once.
  const exec: Exec = async (command, args, options) => {
    try {
      return await pi.exec(command, args, options);
    } catch (error) {
      return { stdout: "", stderr: String(error), code: 1, killed: false };
    }
  };
  // Kept for the extension's life, so a second `/artifacts` shows the cards it already read at once.
  const reader = makeArtifactReader(exec, findHubPlaces());
  // Each sent approval or rejection, kept until Pi reloads, so the list marks it on every open.
  const decisions = new Map<string, Decision>();
  let vault: Promise<string | null> | null = null;
  const findVault = (): Promise<string | null> => {
    vault ??= findVaultFolder(exec).then((folder) => {
      // A failed `nobs vault path` is asked again on the next open.
      if (folder === null) vault = null;
      return folder;
    });
    return vault;
  };
  pi.registerCommand("artifacts", {
    description: "Read and comment on the artifacts of the hub's sessions",
    handler: async (args, ctx) => (isHelpRequest(args) ? showHelp(pi, "artifacts") : openArtifacts(ctx, exec, reader, findVault, decisions)),
  });
}

/** Returns the hub's state folder, as the hub finds it, and this pane, which is the hub's own. */
function findHubPlaces(): HubPlaces {
  const stateHome = process.env.XDG_STATE_HOME || join(homedir(), ".local", "state");
  return { stateFolder: join(stateHome, "pde", "hub"), ownPane: process.env.HERDR_PANE_ID || null };
}

/** Finds the run folder and opens the list at once; the rows arrive while the user waits. */
export async function openArtifacts(
  ctx: ExtensionCommandContext,
  exec: Exec,
  reader: ArtifactReader,
  findVault: () => Promise<string | null>,
  decisions: Map<string, Decision>,
): Promise<void> {
  const run = findRunFolder(findHubNextKeep().command, process.env.HUB_RUN);
  if (run === null) {
    ctx.ui.notify("no hub run folder: run hub next --run DIR, or set HUB_RUN", "info");
    return;
  }
  // Started now, so the first read of a file does not wait for `nobs`.
  void findVault();
  await openArtifactScreen(ctx, {
    readList: (show, fresh) => reader.readList(run, show, fresh),
    load: async (artifact) =>
      artifact.source.kind === "file" ? readArtifact(artifact.source.path, await findVault()) : { ok: false, message: artifact.source.reason },
    send: (target) => sendComment(target, run, exec),
    decide: (target) => sendDecision(target, run, exec),
    decisions,
  });
}
