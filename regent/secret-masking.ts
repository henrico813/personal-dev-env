/**
 * Masks secrets in regent's tool results before Pi saves them or the model
 * reads them, and refuses sops decrypt commands. The masking rules live in
 * `secret-rules.js`, which the OpenCode plugin uses too. Read
 * `registerSecretMasking`, `maskToolResult` and `findRefusedCommand` first.
 */
import type {
  BashToolCallEvent,
  ExtensionAPI,
  ToolCallEvent,
  ToolCallEventResult,
  ToolResultEvent,
  ToolResultEventResult,
} from "@earendil-works/pi-coding-agent";
import { MARK, maskText, maskValue } from "./secret-rules.js";

const DECRYPT_REFUSAL = "refused: this prints secrets; use pde-sops-peek FILE [KEY.PATH]";
// OpenCode's deny rules, `$sopsDeny` in chezmoi/dot_config/opencode/modify_opencode.json,
// so change both lists together. This list adds
// joined short flags such as `sops -di demo.enc`, which those rules miss.
const JOINED_DECRYPT_FLAG = /sops .*(?<=\s)-(?:[A-Za-z]+d|d[A-Za-z])[A-Za-z]*(?!\S)/s;
const DECRYPT_COMMANDS = ["*sops *-d *", "*sops *decrypt*", "*sops *exec-*"].map(compileShellPattern).concat(JOINED_DECRYPT_FLAG);

/** Masks every tool result and blocks bash calls that would print a decrypted sops file. */
export function registerSecretMasking(pi: ExtensionAPI): void {
  pi.on("tool_result", (event) => maskToolResult(event));
  pi.on("tool_call", (event) => refuseDecryptCall(event));
}

/**
 * Masks every text part of a tool result and every string in its details, in
 * error results too, since a Pi error result can hold command output. Pi drops
 * the result's `structuredContent` once `content` is replaced.
 */
export function maskToolResult(event: ToolResultEvent): ToolResultEventResult {
  try {
    const content = event.content.map((part) => (part.type === "text" ? { ...part, text: maskText(part.text) } : part));
    return { content, details: maskValue(event.details) };
  } catch {
    // Pi keeps the unmasked result when a handler throws, so hide all of it.
    return { content: [{ type: "text", text: MARK }], details: {} };
  }
}

/** Returns the refusal for a bash command that would print a decrypted sops file, or null. */
export function findRefusedCommand(command: string): string | null {
  return DECRYPT_COMMANDS.some((pattern) => pattern.test(command)) ? DECRYPT_REFUSAL : null;
}

/** Blocks a bash call that would print a decrypted sops file. The `tool_call` handler. */
function refuseDecryptCall(event: ToolCallEvent): ToolCallEventResult | undefined {
  // The same check as Pi's `isToolCallEventType`, which tests cannot import without Pi installed.
  if (event.toolName !== "bash") return undefined;
  const reason = findRefusedCommand((event as BashToolCallEvent).input.command);
  return reason === null ? undefined : { block: true, reason };
}

/**
 * Compiles a shell pattern as OpenCode's permission rules read it. `*` matches
 * any text, line breaks included, and a trailing ` *` is optional, so
 * `sops -d *` also matches `sops -d`. OpenCode checks each part of a joined
 * command, but this checks the whole text, so it also refuses `which sops && ls -d x`.
 */
function compileShellPattern(pattern: string): RegExp {
  const escaped = pattern.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replaceAll("*", ".*");
  const body = escaped.endsWith(" .*") ? `${escaped.slice(0, -3)}( .*)?` : escaped;
  return new RegExp(`^${body}$`, "s");
}
