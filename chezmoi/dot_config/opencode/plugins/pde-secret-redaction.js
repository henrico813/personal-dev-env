// Replaces secret values in every finished tool result before OpenCode saves
// it or sends it to the model, so `cat .env` or `docker inspect` cannot leak.
const MARK = "[redacted]";

// Key names such as jwt_secret_key, GITEA_TOKEN, DB_PASS or apiKey.
const SECRET_NAME = /(?:secret|token|passw(?:or)?d|passphrase|pass(?![a-z])|pwd|jwt|salt|api[_-]?key|private[_-]?key|access[_-]?key|credential|[_.-]key)/i;
// Key names whose value may be a passphrase of several words.
const PASSWORD_NAME = /passw(?:or)?d|passphrase|pass(?![a-z])/i;
// A value of plain words, such as a passphrase, runs to a quote or the line's end.
// Any other value ends at the first space or quote.
const ASSIGNMENT = /(?<![\w.-])([\w.-]+)(["']?[ \t]*[:=][ \t]*["']?)([^\s"',;}\]()[<>{=#/:]+(?:[ \t]+[^\s"',;}\]()[<>{=#/:]+)*(?=["']|[ \t]*(?:\r?\n|$))|[^\s"',;}\]]+)/g;
const AUTH_HEADER = /\b((?:Bearer|Basic)[ \t]+)([\w.~+/-]{8,}=*)/gi;
const URL_PASSWORD = /(\b[a-z][a-z0-9+.-]*:\/\/[^\s:/@]+:)([^\s/@]+)(@)/gi;
// The password after any `-u` or `--user` flag, such as curl's, which joins the user name and password with a colon.
const USER_FLAG = /((?<![\w-])(?:-u[ \t]*|-[A-Za-z]+u[ \t]+|--user[ \t=][ \t]*)["']?([^\s:"'@-][^\s:"'@]*):)([^\s"']+)/g;
const PRIVATE_KEY = /(-----BEGIN [A-Z ]*PRIVATE KEY-----)[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----)/g;
// Names and code, such as GITHUB_TOKEN, new_password, hashedPassword, SecretStr or cfg.Token.
const IDENTIFIER = /^(?:[A-Z]+(?:_[A-Z]+)+|[a-z]+(?:_[a-z]+)+|[a-z]+(?:[A-Z][a-z]*)+\d*|[A-Z][a-z]+(?:[A-Z][a-z]*)+|[A-Za-z_]+(?:\.[A-Za-z_]+)+)$/;
// A name holding one of these words, such as apiKey or my-secret-name, names a secret and is not one.
const SECRET_WORD = /pass|token|secret|key|credential/i;
// Words that make a key's digit-only value a count, an ID or a time, such as tokens in max_tokens.
const COUNT_WORDS = new Set(["tokens", "count", "limit", "max", "total", "size", "id", "ttl", "expires", "expiry"]);

// Placeholders, templates and paths, such as ${DB_PASSWORD}, %s, {file:...} or /run/secrets/db.
function isReference(value) {
  return /^[$%{<~/.[`]/.test(value);
}

// Skip code syntax and plain names, such as cfg.Token or GITHUB_TOKEN, so agents can still edit around them.
function looksSecret(key, value) {
  if (value.length < 8 || isReference(value)) return false;
  // Digits are a count or an ID only under a key such as max_tokens.
  if (/^\d+$/.test(value)) return !hasCountName(key);
  if (/[()[\]<>?]/.test(value) || IDENTIFIER.test(value)) return false;
  if (/^[A-Za-z_.-]+$/.test(value) && SECRET_WORD.test(value)) return false;
  // Versions, such as ^3.893.0 in a lockfile.
  if (/^[\^~<>=]*\d+(\.\d+)+[\w.+-]*$/.test(value)) return false;
  return !/^https?:\/\/[^@\s]*$/.test(value);
}

// True when a key such as max_tokens or tokenCount names a count, an ID or a time.
function hasCountName(key) {
  return key.split(/[_.-]|(?<=[a-z])(?=[A-Z])/).some((word) => COUNT_WORDS.has(word.toLowerCase()));
}

// Keeps a variable such as $DEMO_PASS, and the numeric user and group IDs that docker run's `-u` takes.
function maskUserFlag(match, head, user, password) {
  return isReference(password) || /^\d+$/.test(user + password) ? match : head + MARK;
}

function redactAssignments(text) {
  let output = "";
  let cursor = 0;
  ASSIGNMENT.lastIndex = 0;
  let match;
  while ((match = ASSIGNMENT.exec(text)) !== null) {
    const [, key, separator, words] = match;
    // Only a password key takes the whole run of words; other values end at the first space.
    const value = PASSWORD_NAME.test(key) ? words : words.split(/[ \t]/)[0];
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

function redactText(text) {
  return redactAssignments(text.replace(PRIVATE_KEY, `$1\n${MARK}\n$2`))
    .replace(AUTH_HEADER, `$1${MARK}`)
    .replace(URL_PASSWORD, (match, head, password, at) => (isReference(password) ? match : head + MARK + at))
    .replace(USER_FLAG, maskUserFlag);
}

// Only strings, arrays and plain objects change; images and class instances stay.
function redactValue(value) {
  if (typeof value === "string") return value.startsWith("data:") ? value : redactText(value);
  if (Array.isArray(value)) return value.map(redactValue);
  if (value !== null && typeof value === "object" && Object.getPrototypeOf(value) === Object.prototype) {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, redactValue(item)]));
  }
  return value;
}

export default {
  id: "pde.secret-redaction",
  async setup(ctx) {
    await ctx.tool.hook("execute.after", (event) => {
      // OpenCode error events carry no command output; see tool.ts lines 131-149.
      if (event.status === "completed") event.result = redactValue(event.result);
    });
  },
};
