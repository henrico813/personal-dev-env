/**
 * The help for `/artifacts`. Kept apart from `artifact-viewer.ts`, which
 * needs Pi, so plain `node --test` can load it.
 */
import type { HelpSection } from "./help.ts";

/** The help for `/artifacts --help`. `index.ts` passes it to `registerHelp`. */
export const ARTIFACTS_HELP: HelpSection[] = [
  {
    command: "artifacts",
    usage: "read and comment on session artifacts",
    title: "Read the plans, design docs and research notes each session's card or reports name, and comment on them.",
    rows: [
      { term: "j/k", text: "move, or scroll the reader" },
      { term: "space/b", text: "page down or up in the reader" },
      { term: "Enter", text: "read the artifact" },
      { term: "c", text: "comment on the current line" },
      { term: "f", text: "comment on the whole file" },
      { term: "\\ Enter", text: "a new line in a comment" },
      { term: "r", text: "read every card again, or retry a failed read or send" },
      { term: "e", text: "edit a draft after a failed send" },
      { term: "Esc", text: "back, then close" },
      { term: "", text: "The list opens at once and fills in as sessions are read. A card read once shows at once the next time, until r." },
      { term: "", text: "A comment goes to the session whose row you picked, with hub send. Its agent answers in its own tab and its next report." },
    ],
  },
];
