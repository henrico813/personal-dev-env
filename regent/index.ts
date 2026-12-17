/**
 * Regent, the Pi extension a hub runs in. It draws the board strip above
 * the input, `/q` and `/ql` answer the waiting questions, each tool call
 * shows as one line, `/tools` shows or hides their full output, and
 * `/help` explains each feature. It masks secrets in tool results and refuses
 * sops decrypt commands. Load it with `pi -ne -e <path>/index.ts`.
 * Read this file first, since it registers each part of the extension.
 */
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { ANSWER_HELP } from "./answer-help.ts";
import { registerAnswerPath } from "./answer-path.ts";
import { isHelpRequest, registerHelp, showHelp } from "./help.ts";
import { registerSecretMasking } from "./secret-masking.ts";
import { registerToolLines, TOOL_HELP } from "./tool-lines.ts";

/** Registers every part of the extension. Pi calls it once at load. */
export default function hubView(pi: ExtensionAPI): void {
  // The launcher loads regent before the Claude bridge, so masking and refusal run before the bridge sees a call or result.
  registerSecretMasking(pi);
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
