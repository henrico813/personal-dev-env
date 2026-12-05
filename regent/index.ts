/**
 * Regent, the Pi extension a hub runs in. It draws the board strip above
 * the input, `/q` and `/ql` answer the waiting questions, each tool call
 * shows as one line, `/tools` shows or hides their full output, and
 * `/help` explains each feature. Start it with the `regent` command, which
 * pde-installer's full profile installs, or with `pi -ne -e <path>/index.ts`.
 * Read this file first, since it registers each part of the extension.
 */
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { ANSWER_HELP } from "./answer-help.ts";
import { registerAnswerPath } from "./answer-path.ts";
import { isHelpRequest, registerHelp, showHelp } from "./help.ts";
import { registerToolLines, TOOL_HELP } from "./tool-lines.ts";

/** Registers every part of the extension. Pi calls it once at load. */
export default function hubView(pi: ExtensionAPI): void {
  registerAnswerPath(pi);
  registerToolLines(pi, process.cwd());
  pi.registerCommand("tools", {
    description: "Show or hide full tool output",
    handler: async (args, ctx) => (isHelpRequest(args) ? showHelp(pi, "tools") : toggleTools(ctx)),
  });
  registerHelp(pi, [...ANSWER_HELP, ...TOOL_HELP]);
}

/** Flips full tool output for every tool line. The `/tools` handler. */
function toggleTools(ctx: ExtensionContext): void {
  const expanded = !ctx.ui.getToolsExpanded();
  ctx.ui.setToolsExpanded(expanded);
  ctx.ui.notify(expanded ? "tool output shown" : "tool output hidden", "info");
}
