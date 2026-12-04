/**
 * Paints regent's words in the terminal's own 16 colors, as `hub board`
 * does, so a phone app's theme keeps them readable. Pi's own parts keep
 * Pi's theme.
 */

/** What a painted word means, each with `hub board`'s color. */
export type ColorKind = "waits" | "works" | "done" | "held" | "problem" | "quiet";

/** SGR codes that start and end each kind. */
const CODES: Record<ColorKind, [string, string]> = {
  waits: ["35", "39"], // magenta
  works: ["36", "39"], // cyan
  done: ["32", "39"], // green
  held: ["33", "39"], // yellow
  problem: ["31", "39"], // red
  quiet: ["2", "22"], // dim
};

/**
 * Returns `text` in the kind's color, or plain when `NO_COLOR` is set to
 * any value but empty, as https://no-color.org asks.
 */
export function paint(kind: ColorKind, text: string): string {
  if (process.env.NO_COLOR) return text;
  const [start, end] = CODES[kind];
  return `\x1b[${start}m${text}\x1b[${end}m`;
}
