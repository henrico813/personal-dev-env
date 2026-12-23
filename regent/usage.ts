/**
 * `/usage` prints the plan lines of `pde-quota show` into the chat, the
 * same lines OpenCode's /usage shows. Like help, the entry never reaches
 * the model. `pde-quota show` reads saved files and never waits on a provider.
 */
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { type HelpSection, isHelpRequest, showHelp } from "./help.ts";

const ENTRY_TYPE = "regent-usage";
/** OpenCode's plan lines are this wide, which fits a 40-column phone. */
const LINE_WIDTH = 37;
/** `pde-quota show` reads local files only, so a slower answer means it is broken. */
const SHOW_TIMEOUT_MS = 5_000;
const TITLE = "Plan usage";

const run = promisify(execFile);

/** The `/help` section for `/usage`. */
export const USAGE_HELP: HelpSection[] = [
  {
    command: "usage",
    usage: "show plan usage",
    title: "Plan usage, as OpenCode's /usage shows it.",
    rows: [
      {
        term: "",
        text: "Each plan's used share, the age of an old number and the reset time. unknown means no check answered.",
      },
    ],
  },
];

/** Registers `/usage` and the renderer that prints its lines. */
export function registerUsage(pi: ExtensionAPI): void {
  pi.registerEntryRenderer<{ lines: string[] }>(ENTRY_TYPE, (entry) => ({
    // Pi stops on a line wider than the screen.
    render: (width: number) => (entry.data?.lines ?? []).map((line) => line.slice(0, width)),
    invalidate(): void {},
  }));
  pi.registerCommand("usage", {
    description: "Show plan usage",
    handler: async (args) => {
      if (isHelpRequest(args)) return showHelp(pi, "usage");
      pi.appendEntry(ENTRY_TYPE, { lines: await readPlanLines() });
    },
  });
}

/**
 * Returns the title and the plan lines `command show` prints. A failed
 * command gives one line that says so, so `/usage` never shows nothing.
 */
export async function readPlanLines(command = "pde-quota"): Promise<string[]> {
  try {
    const { stdout } = await run(command, ["show", "--width", String(LINE_WIDTH)], { timeout: SHOW_TIMEOUT_MS });
    const lines = stdout.split("\n").filter((line) => line !== "");
    return [TITLE, ...(lines.length > 0 ? lines : ["no plan checked yet"])];
  } catch {
    return [TITLE, `${command} show failed`];
  }
}
