/**
 * The `/qa` screen in Pi. It lists the pending approval requests, and
 * Enter hands the terminal to the approval command, where the user
 * types yes or no. The lines, the keys and the run of the command are
 * in approvals.ts, where tests reach them. Start with
 * `openApprovalList`.
 */
import type { ExtensionCommandContext } from "@earendil-works/pi-coding-agent";
import { Key, decodeKittyPrintable, matchesKey, truncateToWidth } from "@earendil-works/pi-tui";
import { spawnSync } from "node:child_process";
import {
  type ApprovalOutcome,
  type ApprovalScreen,
  drawApprovalScreen,
  ignoreInterruptsDuring,
  makeApprovalScreen,
  pressApprovalKey,
  readPendingRequests,
  runApprovalCommand,
} from "./approvals.ts";
import type { Exec } from "./board.ts";
import { paint } from "./colors.ts";

/** Clears the terminal and puts the cursor on its first line. */
const CLEAR_SCREEN = "\x1b[2J\x1b[H";

/** What the approval screen asks of the rest of the extension. */
export interface ApprovalActions {
  /** Prints a command's help into the chat, such as `qa` for `/qa --help`. */
  showHelp(command: string): void;
  /** Starts a board read, so the strip's `apv` count follows an answer. */
  readBoardNow(): void;
}

/**
 * Opens `/qa`. It reads the pending requests, shows the list, and on
 * Enter runs the approval command for the selected request, then reads
 * and shows the list again. It closes on Esc or `?`, after a failed
 * read, or when nothing is pending.
 */
export async function openApprovalList(ctx: ExtensionCommandContext, exec: Exec, actions: ApprovalActions): Promise<void> {
  if (ctx.mode !== "tui") {
    ctx.ui.notify("/qa needs the terminal", "info");
    return;
  }
  // A Ctrl-C at the command reaches Pi during the next hub read, so the listener spans the whole loop.
  await ignoreInterruptsDuring(async () => {
    let note: string | null = null;
    for (;;) {
      const read = await readPendingRequests(exec);
      if (read.error !== null) {
        ctx.ui.notify(`requests not read: ${read.error}`, "info");
        return;
      }
      if (read.requests.length === 0) {
        const lines = [...read.problems, "no pending requests"];
        ctx.ui.notify((note === null ? lines : [note, ...lines]).join("; "), "info");
        return;
      }
      const outcome = await showApprovalList(ctx, makeApprovalScreen(read, note));
      if (outcome.kind === "close") return;
      if (outcome.kind === "help") return actions.showHelp("qa");
      note = null;
      if (outcome.kind === "open") {
        note = await handTerminalOver(ctx, outcome.id);
        actions.readBoardNow();
      }
    }
  });
}

/** Shows the list until a key closes it, and returns what that key asks. */
function showApprovalList(ctx: ExtensionCommandContext, screen: ApprovalScreen): Promise<ApprovalOutcome> {
  return ctx.ui.custom<ApprovalOutcome>((tui, theme, _keybindings, done) => ({
    render: (width: number): string[] => {
      const cut = (text: string, columns: number) => truncateToWidth(text, columns, "~");
      const lines = drawApprovalScreen(screen, width, cut);
      const heading = theme.fg("accent", lines.shift() ?? "");
      const hint = paint("quiet", lines.pop() ?? "");
      return [heading, ...lines, hint];
    },
    invalidate(): void {},
    handleInput(data: string): void {
      const typed = decodeKittyPrintable(data) ?? data;
      const key = matchesKey(data, Key.escape) ? "escape" : matchesKey(data, Key.enter) ? "enter" : typed;
      const outcome = pressApprovalKey(screen, key);
      if (outcome.kind === "stay") tui.requestRender();
      else done(outcome);
    },
  }));
}

/**
 * Runs the approval command for `id` on Pi's terminal, and returns the
 * line to show after it, or null. The run sits in a new screen's
 * factory, as in Pi's interactive-shell example, and never in a key
 * handler, since `tui.stop` ends the input reader that calls the
 * handler.
 */
function handTerminalOver(ctx: ExtensionCommandContext, id: string): Promise<string | null> {
  return ctx.ui.custom<string | null>((tui, _theme, _keybindings, done) => {
    const note = runApprovalCommand(id, {
      stop: () => {
        tui.stop();
        // Without this, the command's question shows below what Pi last drew.
        process.stdout.write(CLEAR_SCREEN);
      },
      start: () => {
        tui.start();
        tui.requestRender(true);
      },
      spawn: spawnSync,
    });
    done(note);
    // Pi drops this empty screen at once, since `done` already ran.
    return { render: () => [], invalidate: () => {} };
  });
}
