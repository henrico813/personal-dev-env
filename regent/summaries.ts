/**
 * Turns a tool call into the words of its tool line, such as
 * `hub send demo-118-build "go on"` into `sent to demo-118-build`.
 * Imports nothing from Pi, so node:test runs it directly. Start with
 * `summarizeTool`; `PATTERNS` holds the words for bash commands.
 */

/** One command pattern; the first in `PATTERNS` that matches wins. */
export interface Pattern {
  /** A short name for tests, such as `hub send`. */
  name: string;
  /** Matched against the command's words with every option removed. */
  match: RegExp;
  /** The tool line's words. `output` is null until the command ends. */
  words(match: RegExpMatchArray, output: string | null): string;
}

/** Request words for `pde-gh-write pr <kind>`, which gh then runs. */
const REQUEST_WORDS: Record<string, string> = {
  create: "open",
  edit: "edit",
  comment: "comment on",
  review: "review",
  merge: "merge",
  ready: "mark ready",
  close: "close",
  reopen: "reopen",
};

/** Options whose next word is their value, not an argument. */
const VALUE_OPTIONS = new Set(["--run", "--file", "--model", "--workspace", "--note"]);

/** The patterns, in the order of the table on the Interfaces page. */
export const PATTERNS: readonly Pattern[] = [
  { name: "hub send", match: /^hub send (\S+)/, words: (m) => `sent to ${m[1]}` },
  {
    name: "hub read",
    match: /^hub read\b/,
    words: (_m, output) => findFirstHeading(output) ?? "read a report",
  },
  { name: "hub report", match: /^hub report\b/, words: () => "reported to the hub" },
  {
    name: "hub launch",
    // The handoff file follows the worker's name.
    match: /^hub launch \S+ (\S+)/,
    words: (m) => `started a worker from ${findFileName(m[1])}`,
  },
  {
    name: "hub answer",
    match: /^hub answer (\S+)/,
    // `hub answer Q2 A` names no card, and its number must not show.
    words: (m, output) =>
      describeAnswerEcho(output) ??
      (/^Q\d+$/.test(m[1]) ? "answering a question" : `answering a question on ${m[1]}`),
  },
  { name: "hub ask", match: /^hub ask (\S+)/, words: (m) => `asked a question on ${m[1]}` },
  {
    name: "hub checks",
    match: /^hub (status|next|waiting|brief|board)\b/,
    // regent runs hub next in the background, so the call only starts the wait.
    words: (m) => (m[1] === "next" ? "waiting for news" : `checked hub ${m[1]}`),
  },
  { name: "card show", match: /^card show (\S+)/, words: (m) => `read card ${m[1]}` },
  {
    name: "card move",
    match: /^card move (\S+) (\S+)/,
    words: (m) => `moved ${m[1]} to ${m[2]}`,
  },
  { name: "gh pr view", match: /^gh pr view (\d+)/, words: (m) => `read PR #${m[1]}` },
  {
    name: "pde-gh-write",
    match: /^pde-gh-write pr (\w+)(?: (\S+))?/,
    words: (m) => describeRequest(m[1], m[2]),
  },
];

/**
 * Returns the words for any tool call, such as `read card.md` for read.
 * `output` is the tool's text once it has ended, or null.
 */
export function summarizeTool(
  toolName: string,
  args: Record<string, unknown>,
  output: string | null,
): string {
  const path = typeof args.path === "string" ? args.path : ".";
  switch (toolName) {
    case "bash":
      return summarizeCommand(String(args.command ?? ""), output);
    case "read":
      return `read ${path}`;
    case "edit":
      return `edited ${path}`;
    case "write":
      return `wrote ${path}`;
    case "grep":
    case "find":
      return `searched ${String(args.pattern ?? path)}`;
    case "ls":
      return `searched ${path}`;
    default:
      return toolName;
  }
}

/**
 * Returns the words for one bash command. Skips a leading `cd ... &&`,
 * reads only the first command of a chain, and falls back to the
 * command's own text.
 */
export function summarizeCommand(command: string, output: string | null): string {
  const parts = splitChain(command);
  const first = parts.find((part) => !/^cd(\s|$)/.test(part)) ?? parts[0] ?? "";
  const words = dropOptions(splitWords(first)).join(" ");
  for (const pattern of PATTERNS) {
    const match = words.match(pattern.match);
    if (match) return pattern.words(match, output);
  }
  return first.replace(/\s+/g, " ");
}

/** Splits a command at each `&&`, `||`, `;`, `|` or newline outside quotes. */
function splitChain(command: string): string[] {
  const parts: string[] = [];
  let current = "";
  let quote: string | null = null;
  for (let i = 0; i < command.length; i++) {
    const char = command[i];
    if (quote) {
      if (char === quote) quote = null;
      current += char;
    } else if (char === "'" || char === '"') {
      quote = char;
      current += char;
    } else if (char === ";" || char === "|" || char === "\n" || command.startsWith("&&", i)) {
      parts.push(current.trim());
      current = "";
      // `&&` and `||` are two characters long.
      if (command[i + 1] === char) i++;
    } else {
      current += char;
    }
  }
  parts.push(current.trim());
  return parts.filter((part) => part !== "");
}

/** Splits one command into words, removing the quotes around each. */
function splitWords(command: string): string[] {
  const words: string[] = [];
  for (const found of command.matchAll(/"([^"]*)"|'([^']*)'|(\S+)/g)) {
    words.push(found[1] ?? found[2] ?? found[3]);
  }
  return words;
}

/**
 * Removes each option and the value after one in `VALUE_OPTIONS`, so
 * `hub send --run r demo-118-build` matches `^hub send (\S+)`.
 */
function dropOptions(words: string[]): string[] {
  const kept: string[] = [];
  for (let i = 0; i < words.length; i++) {
    if (VALUE_OPTIONS.has(words[i])) i++;
    else if (!words[i].startsWith("-")) kept.push(words[i]);
  }
  return kept;
}

/** Returns a report's first `#` heading without its hashes, or null. */
function findFirstHeading(output: string | null): string | null {
  const heading = output?.match(/^#+\s+(.+)$/m);
  return heading ? heading[1].trim() : null;
}

/**
 * Returns `hub answer`'s echo without the question number, such as
 * `answered 'Old logs?' (DEMO-102): A`, or null before it prints. The
 * echo of `KEY Qn ANSWER` and of `Qn ANSWER` differ, as `asking.rs`
 * prints them.
 */
function describeAnswerEcho(output: string | null): string | null {
  const keyed = output?.match(/^(\S+) Q\d+ answered ('.*?'): (.*)$/m);
  if (keyed) return `answered ${keyed[2]} (${keyed[1]}): ${keyed[3]}`;
  const shared = output?.match(/^Q\d+ \((\S+)\) (.*) -> (.*)$/m);
  return shared ? `answered '${shared[2]}' (${shared[1]}): ${shared[3]}` : null;
}

/** Returns words such as `asked to merge #82` for a pde-gh-write call. */
function describeRequest(kind: string, target: string | undefined): string {
  // Only a number surely names the pull request; any other word may be
  // an option's value, such as a create's title.
  const pr = target !== undefined && /^\d+$/.test(target) ? `#${target}` : "a PR";
  return `asked to ${REQUEST_WORDS[kind] ?? kind} ${pr}`;
}

/** Returns the last part of a path, such as `x.md` for `~/h/x.md`. */
function findFileName(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}
