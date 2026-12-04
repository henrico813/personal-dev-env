/**
 * The help sections for tool lines and `/tools`. Kept apart from
 * `tool-lines.ts`, which needs Pi, so plain `node --test` can load it.
 */
import type { HelpSection } from "./help.ts";

/** Help for `/tools` and the tool line legend, in the overview. */
export const TOOL_HELP: HelpSection[] = [
  {
    command: "tools",
    usage: "show or hide full tool output",
    title: "/tools: show or hide full tool output",
    rows: [{ term: "", text: "Each tool call shows as one line. /tools shows each call's full output under its line, and /tools again hides it." }],
  },
  {
    title: "Tool lines:",
    rows: [
      { term: "", text: 'One line per tool call, such as "· sent to demo-118-build".' },
      { term: "failed (exit N)", text: "the call failed, in red" },
    ],
  },
];
