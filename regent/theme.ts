/**
 * Picks Pi's theme from the color profile pde-installer saved, so Pi's
 * chrome matches the terminal, nvim and OpenCode, and tells `colors.ts`
 * to paint regent's words in that profile too. Start with
 * `registerColorTheme`, which does nothing when no saved profile fits,
 * so Pi keeps its own theme and `paint` keeps its ANSI fallback.
 */
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { setPaintProfile } from "./colors.ts";

/** The color profiles pde-installer saves, each the name of a Pi theme file. */
export const COLOR_PROFILES = ["tokyo-night", "everforest-dark", "gruvbox-dark"] as const;

/** One saved color profile. */
export type ColorProfile = (typeof COLOR_PROFILES)[number];

/**
 * Returns the saved profile from PDE config text, or null when the text
 * is not JSON, names no `color_profile`, or names an unknown profile.
 */
export function parseSavedColorProfile(text: string): ColorProfile | null {
  let values: unknown;
  try {
    values = JSON.parse(text) as unknown;
  } catch {
    return null;
  }
  if (typeof values !== "object" || values === null) return null;
  const saved = (values as Record<string, unknown>)["color_profile"];
  return typeof saved === "string" && (COLOR_PROFILES as readonly string[]).includes(saved)
    ? (saved as ColorProfile)
    : null;
}

/** Returns the profile saved under `home`, or null when none is readable. */
export function readSavedColorProfile(home: string): ColorProfile | null {
  try {
    return parseSavedColorProfile(readFileSync(join(home, ".config", "pde", "config.json"), "utf8"));
  } catch {
    return null;
  }
}

/** Sets Pi's theme from the saved profile at each session start. */
export function registerColorTheme(pi: ExtensionAPI, home: string): void {
  pi.on("session_start", (_event, ctx: ExtensionContext) => {
    const profile = readSavedColorProfile(home);
    setPaintProfile(profile);
    if (!ctx.hasUI) return;
    if (profile !== null) ctx.ui.setTheme(profile);
  });
}
