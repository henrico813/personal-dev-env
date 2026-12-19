/**
 * Re-registers Pi's built-in tools under their own names, delegating
 * `execute` to the original, so each call shows as one tool line.
 * Follows Pi's `examples/extensions/built-in-tool-renderer.ts`.
 */
import type { AgentToolResult, ExtensionAPI } from "@earendil-works/pi-coding-agent";
import {
  createBashTool,
  createEditTool,
  createFindTool,
  createGrepTool,
  createLsTool,
  createReadTool,
  createWriteTool,
} from "@earendil-works/pi-coding-agent";
import { Container, Text, truncateToWidth } from "@earendil-works/pi-tui";
import { paint } from "./colors.ts";
import { findHubNextKeep, keepHubNext, runsHubNext } from "./hub-next.ts";
import { summarizeTool } from "./summaries.ts";

export { TOOL_HELP } from "./tool-help.ts";

/** The built-in tools this file re-registers, with the factory for each. */
const FACTORIES = {
  bash: createBashTool,
  read: createReadTool,
  edit: createEditTool,
  write: createWriteTool,
  grep: createGrepTool,
  find: createFindTool,
  ls: createLsTool,
} as const;

/** The built-in tools this file re-registers. */
export const TOOL_NAMES = Object.keys(FACTORIES) as (keyof typeof FACTORIES)[];

/**
 * Registers each tool in `TOOL_NAMES` with `renderCall` drawing the
 * tool line while it runs and `renderResult` drawing it once it ends,
 * with "failed (exit N)" or, when `expanded`, the tool's text output.
 * A bash call that runs `hub next` goes to `keepHubNext` instead of bash.
 */
export function registerToolLines(pi: ExtensionAPI, cwd: string): void {
  for (const name of TOOL_NAMES) {
    const original = FACTORIES[name](cwd);
    pi.registerTool({
      name,
      label: name,
      description: original.description,
      parameters: original.parameters,
      // "self" drops the padded box Pi draws around each call.
      renderShell: "self",
      execute: async (toolCallId, params, signal, onUpdate, ctx) => {
        // regent runs hub next itself, so the hub's turn can end while it waits.
        if (name === "bash" && runsHubNext(params.command)) {
          return keepHubNext(params.command, findHubNextKeep(), ctx.sessionManager.getSessionFile() ?? null);
        }
        return original.execute(toolCallId, params, signal, onUpdate, ctx);
      },
      renderCall(args, _theme, context) {
        // Pi draws the call and then the result on every update. While the
        // tool runs, only this draws the line. Once it ends, renderResult
        // draws it, since `hub read` and `hub answer` take words from output.
        if (!context.isPartial) return new Container();
        return drawLine(summarizeTool(name, args, null), null);
      },
      renderResult(result, { expanded }, theme, context) {
        if (context.isPartial) return new Container();
        const output = readText(result);
        const failure = context.isError ? describeFailure(readExitCode(output)) : null;
        const line = drawLine(summarizeTool(name, context.args, output), failure);
        if (!expanded || output === "") return line;
        const box = new Container();
        box.addChild(line);
        box.addChild(new Text(theme.fg("toolOutput", output), 0, 0));
        return box;
      },
    });
  }
}

/**
 * Returns the exit code in a failed bash result's text, from Pi's
 * `Command exited with code N`, or null.
 */
export function readExitCode(output: string): number | null {
  const found = output.match(/Command exited with code (\d+)/);
  return found ? Number(found[1]) : null;
}

/** Returns "failed (exit N)", or "failed" when the text names no exit code. */
function describeFailure(exitCode: number | null): string {
  return exitCode === null ? "failed" : `failed (exit ${exitCode})`;
}

/**
 * Returns one row, `· <words>`, cut to the width with the failure kept
 * at its end. The dot is dim and the failure red, as on hub board.
 */
function drawLine(words: string, failure: string | null) {
  return {
    render(width: number): string[] {
      const tail = failure ? ` ${failure}` : "";
      const shown = truncateToWidth(words, Math.max(width - tail.length - 2, 1));
      return [`${paint("quiet", "·")} ${shown}${failure ? paint("problem", tail) : ""}`];
    },
    invalidate(): void {},
  };
}

/** Returns the text parts of a tool result, joined. */
function readText(result: AgentToolResult<unknown>): string {
  return result.content
    .flatMap((part) => (part.type === "text" ? [part.text] : []))
    .join("\n");
}
