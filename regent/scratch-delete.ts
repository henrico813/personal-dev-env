/**
 * Blocks bash calls that delete many sessions' scratch folders at once, with
 * the rules in `command-rules.js`, which the OpenCode plugin uses too.
 */
import type { BashToolCallEvent, ExtensionAPI, ToolCallEvent, ToolCallEventResult } from "@earendil-works/pi-coding-agent";
import { findScratchDelete } from "./command-rules.js";

/** Registers the `tool_call` handler that refuses a scratch delete before it runs. */
export function registerScratchDeleteRefusal(pi: ExtensionAPI): void {
  pi.on("tool_call", (event) => refuseScratchDelete(event));
}

function refuseScratchDelete(event: ToolCallEvent): ToolCallEventResult | undefined {
  // The same check as Pi's `isToolCallEventType`, which tests cannot import without Pi installed.
  if (event.toolName !== "bash") return undefined;
  const reason = findScratchDelete((event as BashToolCallEvent).input.command);
  return reason === null ? undefined : { block: true, reason };
}
