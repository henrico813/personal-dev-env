/**
 * The row layout of regent's tree screen, and its help. Kept apart
 * from `tree-screen.ts`, which needs Pi, so plain `node --test` can
 * load it.
 */
import { paint } from "./colors.ts";
import type { HelpSection } from "./help.ts";

/** The `/help` legend for the tree screen. `/tree` is Pi's own command, so it has no `--help`. */
export const TREE_HELP: HelpSection[] = [
  {
    title: "Tree screen (/tree, or Esc twice):",
    rows: [
      { term: "", text: "Fills the whole screen, so the selected row stays in view when the phone's keyboard is up. The chat and the board strip come back when it closes." },
      { term: "", text: "The keys are Pi's own. A screen too short to list them all below the tree shows one row of them." },
    ],
  },
];

/** Rows the screen needs besides tree rows and keys, for the search line and the list's count row. */
const FRAME_ROWS = 2;

/** The fewest tree rows the list keeps beside Pi's key help. A 16-row phone has this many beside the one-row key hint. */
const FEWEST_ROWS_BESIDE_HELP = 13;

/** The one row of keys a short screen shows in place of Pi's key help. */
const KEY_HINT = "↑↓ move  ←→ page  Enter go  Esc close";

/**
 * Returns how many tree rows a screen of `screenRows` rows has room
 * for, such as 13 of 16. Pi's key help of `keyHelpRows` rows gets
 * room below the list on a tall screen, and the one-row key hint on
 * a short one.
 */
export function countTreeRows(screenRows: number, keyHelpRows: number): number {
  const rowsBesideHelp = screenRows - FRAME_ROWS - keyHelpRows;
  const hasRoomForHelp = rowsBesideHelp >= FEWEST_ROWS_BESIDE_HELP;
  if (hasRoomForHelp) return rowsBesideHelp;
  const rowsBesideHint = screenRows - FRAME_ROWS - 1;
  return Math.max(1, rowsBesideHint);
}

/**
 * Returns the tree screen as exactly `screenRows` rows, so it covers
 * the chat and the board strip. The rows are `body`, then Pi's key
 * help or the one-row key hint when the help does not fit, then
 * blanks.
 */
export function fillTreeScreen(body: readonly string[], keyHelp: readonly string[], screenRows: number): string[] {
  const hasRoomForHelp = screenRows - body.length >= keyHelp.length;
  const keys = hasRoomForHelp ? keyHelp : [paint("quiet", KEY_HINT)];
  const blankCount = Math.max(0, screenRows - body.length - keys.length);
  const blank = Array<string>(blankCount).fill("");
  return [...body, ...keys, ...blank].slice(0, screenRows);
}
