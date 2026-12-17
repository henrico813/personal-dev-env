/**
 * Masks secrets in regent's tool results before Pi saves them or the model
 * reads them, and refuses sops decrypt commands. The rules are a port of the
 * OpenCode plugin in `chezmoi/dot_config/opencode/plugins/pde-secret-redaction.js`,
 * and `testdata/secret-samples.json` checks that both mask the same text. Read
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

const MARK = "[redacted]";

// Key names such as jwt_secret_key, DEMO_API_TOKEN, DB_PASS or apiKey.
const SECRET_NAME = /(?:secret|token|passw(?:or)?d|passphrase|pass(?![a-z])|pwd|jwt|salt|api[_-]?key|private[_-]?key|access[_-]?key|credential|[_.-]key)/i;
const ASSIGNMENT = /(?<![\w.-])([\w.-]+)(["']?[ \t]*[:=][ \t]*["']?)([^\s"',;}\]]+)/g;
const AUTH_HEADER = /\b((?:Bearer|Basic)[ \t]+)([\w.~+/-]{8,}=*)/gi;
const URL_PASSWORD = /(\b[a-z][a-z0-9+.-]*:\/\/[^\s:/@]+:)([^\s/@]+)(@)/gi;
const PRIVATE_KEY = /(-----BEGIN [A-Z ]*PRIVATE KEY-----)[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----)/g;

const DECRYPT_REFUSAL = "refused: this prints secrets; use pde-sops-peek FILE [KEY.PATH]";
// The same patterns as OpenCode's shell deny rules in chezmoi/dot_config/opencode/modify_opencode.json.
const DECRYPT_COMMANDS = ["*sops *-d *", "*sops *decrypt*", "*sops *exec-*"].map(compileShellPattern);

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

/** Replaces secret-looking values in text with `[redacted]`. */
export function maskText(text: string): string {
  return maskAssignments(text.replace(PRIVATE_KEY, `$1\n${MARK}\n$2`))
    .replace(AUTH_HEADER, `$1${MARK}`)
    .replace(URL_PASSWORD, (match: string, head: string, password: string, at: string) => (isReference(password) ? match : head + MARK + at));
}

/**
 * Masks strings recursively in arrays and plain objects. Class instances and
 * strings that start with `data:`, such as an inline image, stay as they are, as
 * in the OpenCode plugin.
 */
export function maskValue(value: unknown): unknown {
  if (typeof value === "string") return value.startsWith("data:") ? value : maskText(value);
  if (Array.isArray(value)) return value.map(maskValue);
  if (value !== null && typeof value === "object" && Object.getPrototypeOf(value) === Object.prototype) {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, maskValue(item)]));
  }
  return value;
}

/** Blocks a bash call that would print a decrypted sops file. The `tool_call` handler. */
function refuseDecryptCall(event: ToolCallEvent): ToolCallEventResult | undefined {
  // The same check as Pi's `isToolCallEventType`, which tests cannot import without Pi installed.
  if (event.toolName !== "bash") return undefined;
  const reason = findRefusedCommand((event as BashToolCallEvent).input.command);
  return reason === null ? undefined : { block: true, reason };
}

function maskAssignments(text: string): string {
  let output = "";
  let cursor = 0;
  ASSIGNMENT.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = ASSIGNMENT.exec(text)) !== null) {
    const [assignment, key, separator, value] = match;
    if (!SECRET_NAME.test(key) || !looksSecret(value)) {
      ASSIGNMENT.lastIndex = match.index + key.length;
      continue;
    }
    output += text.slice(cursor, match.index) + key + separator + MARK;
    cursor = match.index + assignment.length;
  }
  return output ? output + text.slice(cursor) : text;
}

// Placeholders, templates and paths, such as `${DB_PASSWORD}`, `%s`, `{file:...}` or /run/secrets/db.
function isReference(value: string): boolean {
  return /^[$%{<~/.[`]/.test(value);
}

// Skip code syntax and plain names, such as cfg.Token or GITHUB_TOKEN, so agents can still edit around them.
function looksSecret(value: string): boolean {
  if (value.length < 8 || isReference(value)) return false;
  // Counts and IDs, such as a max_tokens of 1234567890.
  if (/^\d+$/.test(value)) return false;
  if (/[()[\]<>?]/.test(value) || /^[\p{L}\p{M}_.!-]+$/u.test(value)) return false;
  // Versions, such as ^3.893.0 in a lockfile.
  if (/^[\^~<>=]*\d+(\.\d+)+[\w.+-]*$/.test(value)) return false;
  return !/^https?:\/\/[^@\s]*$/.test(value);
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
