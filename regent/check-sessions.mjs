/**
 * Counts the lines of Pi or Claude Code session files that regent's masking
 * would still change. Nothing runs it on its own; run it by hand on a hub's
 * saved sessions to check that no secret was saved. It prints only the count,
 * since a counted line may hold a secret. It needs Node 24 or later, which
 * strips the types from the `.ts` file it imports.
 * Run it as `node regent/check-sessions.mjs FILE...`. It exits 1 when the
 * count is above 0, and 2 when given no file or a file it cannot read.
 */
import { readFileSync } from "node:fs";
import { maskText, maskValue } from "./secret-masking.ts";

export function countUnmaskedLines(files) {
  let count = 0;
  for (const file of files) {
    for (const line of readFileSync(file, "utf8").split("\n")) {
      if (isUnmasked(line)) count += 1;
    }
  }
  return count;
}

// Compares parsed JSON, since the `\n` escapes of a masked private key let the key rule match the raw line again.
function isUnmasked(line) {
  let value;
  try {
    value = JSON.parse(line);
  } catch {
    return maskText(line) !== line;
  }
  return JSON.stringify(maskValue(value)) !== JSON.stringify(value);
}

if (import.meta.main) {
  const files = process.argv.slice(2);
  if (files.length === 0) {
    console.error("usage: node check-sessions.mjs FILE...");
    process.exit(2);
  }
  try {
    const count = countUnmaskedLines(files);
    console.log(count);
    process.exitCode = count > 0 ? 1 : 0;
  } catch (error) {
    // Name only the file, since a stack trace is noise and exit 1 means a secret was found.
    console.error(`check-sessions: cannot read ${error.path}`);
    process.exitCode = 2;
  }
}
