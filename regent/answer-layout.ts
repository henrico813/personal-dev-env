/**
 * Where the /q list sits in the pane. Kept apart from `answer-list.ts`,
 * which needs Pi, so plain `node --test` can load it.
 */

/** Pi's overlay place for a screen in the bottom of the pane that may grow past half, as /q does to show 5 waits. */
export const BOTTOM_GROWING = {
  overlay: true,
  overlayOptions: { anchor: "bottom-left", width: "100%", maxHeight: "100%", margin: 0 },
} as const;

/** Returns the rows of the bottom half of a pane `rows` tall. */
export function countHalfRows(rows: number): number {
  return Math.floor(rows / 2);
}
