/**
 * Regent's help text, laid out as a CLI's. `/help` prints the overview,
 * and `/<command> --help` prints one command's help. Each feature file
 * exports its own sections, and `index.ts` passes them all to one
 * `registerHelp` call. Help prints into the chat as an entry, which
 * never reaches the model.
 */
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { paint } from "./colors.ts";

/** One row of help, a term and its words, such as a key and what it does. */
export interface HelpRow {
  term: string;
  text: string;
}

/**
 * A part of the help. A section with a `command` gives that command's
 * row under Usage and its `--help` text; a section without one prints
 * in the overview as a legend under its title.
 */
export interface HelpSection {
  command?: string;
  /** The command's one line, such as "show or hide full tool output". */
  usage?: string;
  title: string;
  rows: HelpRow[];
}

/** The overview's entry type and the topic that names it. */
const ENTRY_TYPE = "regent-help";
const OVERVIEW = "";

/** Rows the overview always ends its Usage list with. */
const FIXED_USAGE: HelpRow[] = [
  { term: "/help", text: "this help" },
  { term: "/CMD --help", text: "one command's help" },
  { term: "/hotkeys", text: "Pi's own keys" },
];

/** The color legend, as on hub board. */
const COLORS: HelpSection = {
  title: "Colors, as on hub board:",
  rows: [
    { term: paint("waits", "magenta"), text: "waits on you" },
    { term: paint("works", "cyan"), text: "works now" },
    { term: paint("done", "green"), text: "done or passing" },
    { term: paint("held", "yellow"), text: "held up" },
    { term: paint("problem", "red"), text: "a problem" },
    { term: paint("quiet", "dim"), text: "quiet" },
  ],
};

/** Registers `/help` and the renderer that prints help into the chat. */
export function registerHelp(pi: ExtensionAPI, sections: HelpSection[]): void {
  pi.registerEntryRenderer<{ topic: string }>(ENTRY_TYPE, (entry) => ({
    render: (width: number) => formatHelp(sections, entry.data?.topic ?? OVERVIEW, width),
    invalidate(): void {},
  }));
  pi.registerCommand("help", {
    description: "Show regent's help",
    handler: async () => showHelp(pi, OVERVIEW),
  });
}

/** Returns whether a command's arguments ask for its help, as `--help` does. */
export function isHelpRequest(args: string): boolean {
  return args.trim() === "--help";
}

/** Prints the help for `topic`, a command name, or the overview for "". */
export function showHelp(pi: ExtensionAPI, topic: string): void {
  pi.appendEntry(ENTRY_TYPE, { topic });
}

/**
 * Returns the help for `topic` as lines no wider than `width`, the
 * overview for "" or one command's help for its name.
 */
export function formatHelp(sections: HelpSection[], topic: string, width: number): string[] {
  if (topic !== OVERVIEW) {
    const section = sections.find((s) => s.command === topic);
    if (section) return formatCommand(section, width);
  }
  const usage = sections
    .filter((s) => s.command)
    .map((s) => ({ term: `/${s.command}`, text: s.usage ?? "" }));
  const lines = ["regent: the hub's screen in Pi", "", "Usage:"];
  lines.push(...formatRows([...usage, ...FIXED_USAGE], width));
  for (const legend of [...sections.filter((s) => !s.command), COLORS]) {
    lines.push("", ...wrapWords(legend.title, width, ""), ...formatRows(legend.rows, width));
  }
  return lines;
}

/** Returns one command's help, with its title, `Usage: /<command>` and its rows. */
function formatCommand(section: HelpSection, width: number): string[] {
  const lines = [...wrapWords(section.title, width, ""), "", `Usage: /${section.command}`];
  const keys = section.rows.filter((row) => row.term !== "");
  const notes = section.rows.filter((row) => row.term === "");
  for (const note of notes) lines.push("", ...wrapWords(note.text, width, ""));
  if (keys.length > 0) lines.push("", "Keys:", ...formatRows(keys, width));
  return lines;
}

/**
 * Returns rows as `  term  text`, with each row's text wrapped under its
 * first word. A row with an empty term is a plain paragraph.
 */
function formatRows(rows: HelpRow[], width: number): string[] {
  const column = Math.max(...rows.map((row) => visibleLength(row.term))) + 4;
  // Below about 12 columns of text, each row's text starts on its own line.
  const textBelow = column + 12 > width;
  return rows.flatMap((row) => {
    if (row.term === "") return wrapWords(row.text, width, "");
    if (textBelow) return [`  ${row.term}`, ...wrapWords(row.text, width, "      ")];
    const head = `  ${row.term}${" ".repeat(column - 2 - visibleLength(row.term))}`;
    const [first, ...rest] = wrapWords(row.text, width - column, "");
    return [head + first, ...rest.map((line) => " ".repeat(column) + line)];
  });
}

/**
 * Returns `text` wrapped at spaces into lines of `width`, each after
 * `indent`. A word too long for one line is split, since Pi stops on a
 * line wider than the screen.
 */
export function wrapWords(text: string, width: number, indent: string): string[] {
  const room = Math.max(1, width - indent.length);
  const words = text.split(" ").flatMap((word) => word.match(new RegExp(`.{1,${room}}`, "g")) ?? [word]);
  const lines: string[] = [];
  let line = "";
  for (const word of words) {
    if (line && indent.length + line.length + 1 + word.length > width) {
      lines.push(indent + line);
      line = word;
    } else {
      line = line ? `${line} ${word}` : word;
    }
  }
  lines.push(indent + line);
  return lines;
}

/** Returns the text's length without color codes. */
function visibleLength(text: string): number {
  return text.replace(/\x1b\[[0-9;]*m/g, "").length;
}
