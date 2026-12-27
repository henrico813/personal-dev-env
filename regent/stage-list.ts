/**
 * The `/qr` and `/ql` card lists, one stage at a time. It takes the
 * stage's cards from the last board read, holds the vim move, and
 * draws a card's detail. It imports nothing from Pi at run time, so
 * `node --test` runs its tests. Start with `listStageCards`.
 */
import { type Board, type Cut } from "./board.ts";
import { PHONE_COLUMNS } from "./queue.ts";

/** A card stage a queue screen lists. */
export type StageName = "active" | "in-review";

/** How a problem line of the board reply starts when the hub could not read the cards. */
const CARDS_PROBLEM = "cards:";

/** One card of a stage, with its next step in the hub's words, such as `fix_ci (PR #336 fails)`. */
export interface StageCard {
  key: string;
  title: string;
  next: string;
}

/**
 * Returns the cards of `stage` from the board reply, in reply order,
 * each with the hub's next step, such as `fix_ci (PR #336 fails)`. It
 * runs no command, so the screen opens at once.
 */
export function listStageCards(board: Board, stage: StageName): StageCard[] {
  return board.cards
    .filter((card) => card.stage === stage)
    .map((card) => {
      const next = card.next_detail === null ? card.next : `${card.next} (${card.next_detail})`;
      return { key: card.key, title: card.title, next };
    });
}

/**
 * Returns the line a stage list shows above its cards when they may be
 * old or not all there, or null when the last read gave them all. It
 * gives `board not read since 15:06: no vault` after a failed read, and
 * `cards not read: card: no default vault` from the hub's problem line.
 */
export function describeListWarning(board: Board, error: string | null): string | null {
  if (error !== null) return `board not read since ${board.read_at}: ${error}`;
  const line = board.problems.find((problem) => problem.startsWith(CARDS_PROBLEM));
  return line === undefined ? null : `cards not read: ${line.slice(CARDS_PROBLEM.length).trim()}`;
}

/**
 * Moves a selection by one vim key: `j` down, `k` up, `g` first,
 * `G` last. The result stays inside the list, and any other key
 * leaves the selection where it is.
 */
export function moveStageSelection(index: number, key: string, length: number): number {
  if (length <= 0) return 0;
  const at = Math.min(Math.max(index, 0), length - 1);
  const moved = key === "j" ? at + 1 : key === "k" ? at - 1 : key === "g" ? 0 : key === "G" ? length - 1 : at;
  return Math.min(Math.max(moved, 0), length - 1);
}

/**
 * Returns a card's detail lines, each cut to `width` or 40 columns,
 * whichever is less, so none wraps on a phone.
 */
export function drawStageDetail(card: StageCard, stage: StageName, width: number, cut: Cut): string[] {
  const columns = Math.min(width, PHONE_COLUMNS);
  return [`${card.key} ${card.title}`, `stage: ${stage}`, `next: ${card.next}`].map((line) => cut(line, columns));
}
