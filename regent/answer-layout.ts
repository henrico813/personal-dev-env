/**
 * The overlay place and row count of the /q question list. Kept apart
 * from `answer-list.ts`, which needs Pi, so plain `node --test` can
 * load it.
 */

/** Pi's overlay place for the /q list, at the bottom of the pane. It may grow past half the pane to show 5 questions. */
export const BOTTOM_GROWING = {
  overlay: true,
  overlayOptions: { anchor: "bottom-left", width: "100%", maxHeight: "100%", margin: 0 },
} as const;

/** Returns the rows of the bottom half of a pane `rows` tall. */
export function countHalfRows(rows: number): number {
  return Math.floor(rows / 2);
}
