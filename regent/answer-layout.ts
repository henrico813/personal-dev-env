/**
 * The row layout of the /q answer screen. Kept apart from
 * `answer-screen.ts`, which needs Pi, so plain `node --test` can load it.
 */

/** The screen's rows in three parts, each already wrapped to the screen's width. */
export interface AnswerParts {
  /** The heading and the title, which stay in view. */
  top: readonly string[];
  /** The question's text, which scrolls in the rows left over. */
  text: readonly string[];
  /** The choices, If no reply and the keys, which stay in view. */
  bottom: readonly string[];
}

/** The rows to draw, and the scroll kept in range. */
export interface AnswerLayout {
  rows: string[];
  scroll: number;
}

/**
 * Lays the screen out on exactly `screenRows` rows. The text gets the
 * rows that `top` and `bottom` leave, at least one. When it does not
 * fit, one of its rows becomes a marker such as `↑ 2 above  ↓ 5 below`.
 * A screen too short for all of it, such as a phone with its keyboard
 * up, drops rows from the top first, but keeps the keys row and one
 * row of text with its marker.
 */
export function layOutAnswer(parts: AnswerParts, scroll: number, screenRows: number): AnswerLayout {
  const { top, bottom } = fitAroundText(parts, screenRows);
  const room = Math.max(1, screenRows - top.length - bottom.length);
  const fits = parts.text.length <= room;
  const textRows = fits ? parts.text.length : Math.max(1, room - 1);
  const kept = Math.min(Math.max(0, scroll), parts.text.length - textRows);
  const shown = parts.text.slice(kept, kept + textRows);
  const below = parts.text.length - kept - textRows;
  const marker = fits ? [] : [describeMore(kept, below)];
  const body = [...top, ...shown, ...marker, ...bottom];
  const blank = Array<string>(Math.max(0, screenRows - body.length)).fill("");
  return { rows: [...body, ...blank].slice(-screenRows), scroll: kept };
}

/** Cuts rows from the top of `top`, then of `bottom`, until two text rows and the keys row fit. */
function fitAroundText(parts: AnswerParts, screenRows: number): { top: string[]; bottom: string[] } {
  const keys = parts.bottom.slice(-1);
  const others = [...parts.top, ...parts.bottom.slice(0, -1)];
  const textRows = Math.min(parts.text.length, 2);
  const spare = Math.max(0, screenRows - textRows - keys.length);
  const cut = Math.max(0, others.length - spare);
  const topCut = Math.min(cut, parts.top.length);
  return {
    top: parts.top.slice(topCut),
    bottom: [...parts.bottom.slice(0, -1).slice(cut - topCut), ...keys],
  };
}

/** Says how many text rows sit above and below the shown ones, such as `↓ 5 below`. */
function describeMore(above: number, below: number): string {
  const up = above > 0 ? `↑ ${above} above` : "";
  const down = below > 0 ? `↓ ${below} below` : "";
  return [up, down].filter(Boolean).join("  ");
}

/** Pi's overlay place for a screen in the bottom half of the pane, as /artifacts shows. */
export const BOTTOM_HALF = {
  overlay: true,
  overlayOptions: { anchor: "bottom-left", width: "100%", maxHeight: "50%", margin: 0 },
} as const;

/** Like `BOTTOM_HALF`, but the screen may grow up past half, as /qq does to show 5 questions. */
export const BOTTOM_GROWING = {
  overlay: true,
  overlayOptions: { anchor: "bottom-left", width: "100%", maxHeight: "100%", margin: 0 },
} as const;

/** Returns the rows of the bottom half of a pane `rows` tall. */
export function countHalfRows(rows: number): number {
  return Math.floor(rows / 2);
}
