import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { ANSWER_HELP } from "./answer-help.ts";
import { ARTIFACTS_HELP } from "./artifact-help.ts";
import { formatHelp } from "./help.ts";
import { STATUS_HELP } from "./status-line.ts";
import { TOOL_HELP } from "./tool-help.ts";
import { TREE_HELP } from "./tree-rows.ts";
import { USAGE_HELP } from "./usage.ts";

/** Every help section regent passes to `registerHelp`. */
const SECTIONS = [...ANSWER_HELP, ...ARTIFACTS_HELP, ...STATUS_HELP, ...TOOL_HELP, ...USAGE_HELP, ...TREE_HELP];

/** The command names regent's files register, such as `q`, without `/help` itself. */
function listRegisteredCommands() {
  const folder = new URL("./", import.meta.url);
  const sources = readdirSync(folder).filter((name) => name.endsWith(".ts"));
  const names = sources.flatMap((name) => {
    const source = readFileSync(new URL(name, folder), "utf8");
    return [...source.matchAll(/registerCommand\("([^"]+)"/g)].map((match) => match[1]);
  });
  return names.filter((name) => name !== "help");
}

/** Returns a line's width on screen, without color codes. */
function measure(line) {
  return line.replace(/\x1b\[[0-9;]*m/g, "").length;
}

describe("formatHelp", () => {
  /** A command added without a help section must fail here, so none ships undocumented. */
  test("formatHelp covers every registered command", () => {
    const commands = listRegisteredCommands();
    const overview = formatHelp(SECTIONS, "", 40);

    assert.ok(commands.includes("q"), `found only: ${commands}`);
    for (const command of commands) {
      assert.ok(overview.some((line) => line.startsWith(`  /${command} `)), `/${command} not in /help`);
      assert.ok(formatHelp(SECTIONS, command, 40).includes(`Usage: /${command}`), `no /${command} --help`);
    }
  });

  /** Pi stops on a line wider than the screen, and the phone has 40 columns. */
  test("formatHelp lines fit 40 columns", () => {
    const topics = ["", ...SECTIONS.flatMap((section) => section.command ?? [])];

    for (const topic of topics) {
      for (const line of formatHelp(SECTIONS, topic, 40)) {
        assert.ok(measure(line) <= 40, `wider than 40 in '${topic}': ${line}`);
      }
    }
  });
});
