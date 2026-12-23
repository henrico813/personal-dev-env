/**
 * Paints regent's words in the saved color profile's hex colors, as the
 * terminal, nvim and OpenCode use, so the board strip matches Pi's chrome.
 * With no saved profile it falls back to the terminal's own 16 colors, as
 * `hub board` does, so a phone app's theme keeps them readable. Pi's own
 * parts keep Pi's theme.
 */
import { homedir } from "node:os";
import { readSavedColorProfile, type ColorProfile } from "./theme.ts";

/** What a painted word means, each with `hub board`'s color. */
export type ColorKind = "waits" | "works" | "done" | "held" | "problem" | "quiet";

/** SGR codes that start and end each kind, used when no profile is saved. */
const CODES: Record<ColorKind, [string, string]> = {
  waits: ["35", "39"], // magenta
  works: ["36", "39"], // cyan
  done: ["32", "39"], // green
  held: ["33", "39"], // yellow
  problem: ["31", "39"], // red
  quiet: ["2", "22"], // dim
};

/**
 * Each profile's hex for a kind, from `terminal.normal` in
 * `chezmoi/.chezmoidata.json`, with `quiet` from `ui.subtle`.
 */
const HEX: Record<ColorProfile, Record<ColorKind, string>> = {
  "tokyo-night": {
    waits: "#bb9af7",
    works: "#7dcfff",
    done: "#9ece6a",
    held: "#e0af68",
    problem: "#f7768e",
    quiet: "#565f89",
  },
  "everforest-dark": {
    waits: "#d699b6",
    works: "#83c092",
    done: "#a7c080",
    held: "#dbbc7f",
    problem: "#e67e80",
    quiet: "#859289",
  },
  "gruvbox-dark": {
    waits: "#b16286",
    works: "#689d6a",
    done: "#98971a",
    held: "#d79921",
    problem: "#cc241d",
    quiet: "#928374",
  },
};

/** The profile `paint` uses, or undefined until first read. */
let cachedProfile: ColorProfile | null | undefined;

/** Sets the profile `paint` uses, or null for the ANSI fallback. */
export function setPaintProfile(profile: ColorProfile | null): void {
  cachedProfile = profile;
}

/** Returns the profile to paint with, reading the saved profile once. */
function currentProfile(): ColorProfile | null {
  if (cachedProfile === undefined) cachedProfile = readSavedColorProfile(homedir());
  return cachedProfile;
}

/** Returns the SGR truecolor start code for a hex color. */
function truecolor(hex: string): string {
  const red = Number.parseInt(hex.slice(1, 3), 16);
  const green = Number.parseInt(hex.slice(3, 5), 16);
  const blue = Number.parseInt(hex.slice(5, 7), 16);
  return `38;2;${red};${green};${blue}`;
}

/**
 * Returns `text` in the kind's color, or plain when `NO_COLOR` is set to
 * any value but empty, as https://no-color.org asks.
 */
export function paint(kind: ColorKind, text: string): string {
  if (process.env.NO_COLOR) return text;
  const profile = currentProfile();
  if (profile !== null) return `\x1b[${truecolor(HEX[profile][kind])}m${text}\x1b[39m`;
  const [start, end] = CODES[kind];
  return `\x1b[${start}m${text}\x1b[${end}m`;
}
