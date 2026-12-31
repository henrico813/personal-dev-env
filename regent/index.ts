/**
 * Regent, the Pi extension a hub runs in. It draws the board strip above
 * the input, `/q` and `/qq` answer the waiting questions, `/qg` shows
 * the suggested cards and rewrites to accept, edit or decline, `/qr` and
 * `/ql` list the in-review and active cards, `/qt` lists every todo
 * card and starts one, `/qa` lists the pending approval requests and
 * runs the approval command for one, `/board` prints all that waits on
 * the user and every card in work, each tool call
 * shows as one line, `/tools` shows or hides their full output, `/usage`
 * shows plan usage, and `/help` explains each feature. It masks secrets in tool results and refuses
 * sops decrypt commands. It runs `hub next` in the background, so its news
 * line starts the hub's next turn. A footer row shows the model, when the
 * last news came, how many reports wait unread and how many artifacts wait
 * on the user's review. It repairs the session files after
 * a failed write, such as on a full disk. It draws Pi's `/tree` screen over the
 * whole terminal, so the selected row stays in view on a phone. `/artifacts`
 * lists the plans, design docs and research notes that the sessions' cards
 * or reports name and that wait on the user's review, once each and only on
 * cards that wait on the user. It shows one as Pi shows markdown, and sends
 * that session an approval, a rejection or a comment.
 * Load it with `pi -ne -e <path>/index.ts`.
 * Read this file first, since it registers each part of the extension.
 */
import type { ExtensionAPI, ExtensionContext, MessageRenderer } from "@earendil-works/pi-coding-agent";
import { getAgentDir, isToolCallEventType } from "@earendil-works/pi-coding-agent";
import { Text } from "@earendil-works/pi-tui";
import { homedir } from "node:os";
import { join } from "node:path";
import { ANSWER_HELP } from "./answer-help.ts";
import { ARTIFACTS_HELP } from "./artifact-help.ts";
import { registerArtifactViewer } from "./artifact-viewer.ts";
import { registerAnswerPath } from "./answer-path.ts";
import { registerCutOffRepair } from "./cut-off-repair.ts";
import { isHelpRequest, registerHelp, showHelp } from "./help.ts";
import { HUB_NEWS_TYPE, registerHubNext } from "./hub-next.ts";
import { setHubCommandTimeout } from "./hub-timeout.ts";
import { registerProcessTitle } from "./process-title.ts";
import { registerScratchDeleteRefusal } from "./scratch-delete.ts";
import { registerSecretMasking } from "./secret-masking.ts";
import { registerStatusLine, STATUS_HELP } from "./status-line.ts";
import { registerColorTheme } from "./theme.ts";
import { registerToolLines, TOOL_HELP } from "./tool-lines.ts";
import { TREE_HELP } from "./tree-rows.ts";
import { registerTreeScreen } from "./tree-screen.ts";
import { registerUsage, USAGE_HELP } from "./usage.ts";

/** Registers every part of the extension. Pi calls it once at load. */
export default function hubView(pi: ExtensionAPI): void {
  registerProcessTitle(pi);
  // The launcher loads regent before the Claude bridge, so masking and refusal run before the bridge sees a call or result.
  registerSecretMasking(pi);
  registerScratchDeleteRefusal(pi);
  // Runs before the Claude bridge's handler, which gives a call with no timeout 120 seconds.
  pi.on("tool_call", (event) => {
    if (isToolCallEventType("bash", event)) setHubCommandTimeout(event.input);
  });
  registerColorTheme(pi, homedir());
  registerAnswerPath(pi);
  // The same folders the Claude bridge reads.
  registerCutOffRepair(pi, { agentDir: getAgentDir(), claudeDir: process.env.CLAUDE_CONFIG_DIR ?? join(homedir(), ".claude") });
  registerToolLines(pi, process.cwd());
  registerHubNext(pi);
  registerStatusLine(pi);
  registerUsage(pi);
  registerTreeScreen(pi);
  registerArtifactViewer(pi);
  pi.registerMessageRenderer(HUB_NEWS_TYPE, renderHubNews);
  pi.registerCommand("tools", {
    description: "Show or hide full tool output",
    handler: async (args, ctx) => (isHelpRequest(args) ? showHelp(pi, "tools") : toggleTools(ctx)),
  });
  registerHelp(pi, [...ANSWER_HELP, ...ARTIFACTS_HELP, ...STATUS_HELP, ...TOOL_HELP, ...USAGE_HELP, ...TREE_HELP]);
}

/** Flips full tool output for every tool line. The `/tools` handler. */
function toggleTools(ctx: ExtensionContext): void {
  const expanded = !ctx.ui.getToolsExpanded();
  ctx.ui.setToolsExpanded(expanded);
  ctx.ui.notify(expanded ? "tool output shown" : "tool output hidden", "info");
}

/** Draws a `hub-news` line in the transcript in the theme's accent color. */
const renderHubNews: MessageRenderer = (message, _options, theme) =>
  typeof message.content === "string" ? new Text(theme.fg("accent", message.content), 0, 0) : undefined;
