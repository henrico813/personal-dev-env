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
// Key names whose value may be a passphrase of several words, such as DB_PASSWORD.
const PASSWORD_NAME = /(?:passw(?:or)?d|passphrase)$/i;
// A value of plain words, such as a passphrase, may run to a quote or the line's end.
// Any other value ends at the first space, quote, comma or bracket.
const ASSIGNMENT = /(?<![\w.-])([\w.-]+)(["']?[ \t]*[:=][ \t]*["']?)([^\s"',;}\]()[<>{=#/:]+(?:[ \t]+[^\s"',;}\]()[<>{=#/:]+)*(?=["']|[ \t]*(?:\r?\n|$))|[^\s"',;}\]]+)/g;
const AUTH_HEADER = /\b((?:Bearer|Basic)[ \t]+)([\w.~+/-]{8,}=*)/gi;
const URL_PASSWORD = /(\b[a-z][a-z0-9+.-]*:\/\/[^\s:/@]+:)([^\s/@]+)(@)/gi;
// The password after any `-u` or `--user` flag, such as curl's, which joins the user name and password with a colon.
// After joined flags such as rsync's `-avu`, the user name holds no @, so `alice@host:data/` stays.
const USER_FLAG = /((?<![\w-])(?:(?:-u[ \t]*|--user[ \t=][ \t]*)["']?([^\s:"'@-][^\s:"']*)|-[A-Za-z]+u[ \t]+["']?([^\s:"'@-][^\s:"'@]*)):)([^\s"']+)/g;
const PRIVATE_KEY = /(-----BEGIN [A-Z ]*PRIVATE KEY-----)[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----)/g;
// Names and code, such as GITHUB_TOKEN, new_password, hashedPassword, SecretStr or cfg.Token,
// with an optional leading _ or TypeScript's trailing !.
const IDENTIFIER = /^_*(?:[A-Z]+(?:_[A-Z]+)+|[a-z]+(?:_[a-z]+)+|[a-z]+(?:[A-Z][a-z]*)+\d*|[A-Z][a-z]+(?:[A-Z][a-z]*)+|[A-Za-z_]+(?:\.[A-Za-z_]+)+)!?$/;
// A name with one of these words, such as apiKey or my-secret-name, names a secret and is not one.
const SECRET_WORD = /^(?:pass(?:word|wd|phrase)?|token|secret|key|credential)s?$/i;
// Splits a name into its words, such as max_tokens, tokenCount or my-secret-name.
const NAME_WORD_BREAK = /[_.-]|(?<=[a-z])(?=[A-Z])/;
// One word of an unquoted passphrase. Code such as `args.dry_run`, `||` or `!vault` is not one.
const PASSPHRASE_WORD = /^[\p{L}\p{N}][\p{L}\p{N}!-]*\.?$/u;
// The text of a quoted passphrase up to its closing quote, which may hold commas and the other quote.
const QUOTED_TEXT = new Map([['"', /[^"\r\n]{1,200}(?=")/y], ["'", /[^'\r\n]{1,200}(?=')/y]]);
// Words that make a key's digit-only value a count, an ID or a time, such as tokens in max_tokens.
const COUNT_WORDS = new Set(["tokens", "count", "limit", "max", "total", "size", "id", "ttl", "expires", "expiry"]);

// An inline image such as `data:image/png;base64,iVBOR...`, whose bytes masking would break.
const IMAGE_DATA_URL = /^data:image\/[\w.+-]+;base64,[A-Za-z0-9+/]*={0,2}$/;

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

/** Replaces secret-looking values in text with `[redacted]`. */
export function maskText(text: string): string {
  return maskAssignments(text.replace(PRIVATE_KEY, `$1\n${MARK}\n$2`))
    .replace(AUTH_HEADER, `$1${MARK}`)
    .replace(URL_PASSWORD, (match: string, head: string, password: string, at: string) => (isReference(password) ? match : head + MARK + at))
    .replace(USER_FLAG, maskUserFlag);
}

/**
 * Masks strings recursively in arrays and plain objects. Class instances and
 * base64 image data URLs stay as they are, as in the OpenCode plugin. Other
 * text that starts with `data:`, such as a YAML file, is masked.
 */
export function maskValue(value: unknown): unknown {
  if (typeof value === "string") return IMAGE_DATA_URL.test(value) ? value : maskText(value);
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
    const [, key, separator, words] = match;
    const value = readValue(text, match.index + key.length + separator.length, key, separator, words);
    if (!SECRET_NAME.test(key) || !looksSecret(key, value)) {
      ASSIGNMENT.lastIndex = match.index + key.length;
      continue;
    }
    output += text.slice(cursor, match.index) + key + separator + MARK;
    cursor = match.index + key.length + separator.length + value.length;
    ASSIGNMENT.lastIndex = cursor;
  }
  return output ? output + text.slice(cursor) : text;
}

// Only a password key takes a passphrase, which is its whole quoted text or a run
// of plain words; other values end at the first space.
function readValue(text: string, start: number, key: string, separator: string, words: string): string {
  const firstWord = words.split(/[ \t]/)[0];
  if (!PASSWORD_NAME.test(key)) return firstWord;
  const quoted = QUOTED_TEXT.get(separator.slice(-1));
  if (quoted) {
    quoted.lastIndex = start;
    const passphrase = quoted.exec(text);
    if (passphrase) return passphrase[0];
  }
  return words.split(/[ \t]+/).every((word) => PASSPHRASE_WORD.test(word)) ? words : firstWord;
}

// Placeholders, templates and paths, such as `${DB_PASSWORD}`, `%s`, `{file:...}` or /run/secrets/db.
function isReference(value: string): boolean {
  return /^[$%{<~/.[`]/.test(value);
}

// Skip code syntax and plain names, such as cfg.Token or GITHUB_TOKEN, so agents can still edit around them.
function looksSecret(key: string, value: string): boolean {
  if (value.length < 8 || isReference(value)) return false;
  // Digits are a secret unless the key names a count, an ID or a time, such as max_tokens.
  if (/^\d+$/.test(value)) return !hasCountName(key);
  if (/[()[\]<>?]/.test(value) || IDENTIFIER.test(value)) return false;
  if (/^[A-Za-z_.-]+$/.test(value) && value.split(NAME_WORD_BREAK).some((word) => SECRET_WORD.test(word))) return false;
  // Versions, such as ^3.893.0 in a lockfile.
  if (/^[\^~<>=]*\d+(\.\d+)+[\w.+-]*$/.test(value)) return false;
  return !/^https?:\/\/[^@\s]*$/.test(value);
}

// True when a key such as max_tokens or tokenCount names a count, an ID or a time.
function hasCountName(key: string): boolean {
  return key.split(NAME_WORD_BREAK).some((word) => COUNT_WORDS.has(word.toLowerCase()));
}

// Keeps a variable such as $DEMO_PASS, and the numeric user and group IDs that docker run's `-u` takes.
function maskUserFlag(match: string, head: string, user: string | undefined, joinedUser: string | undefined, password: string): string {
  return isReference(password) || /^\d+$/.test((user ?? joinedUser) + password) ? match : head + MARK;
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
