/**
 * The help for `/artifacts`. Kept apart from `artifact-viewer.ts`, which
 * needs Pi, so plain `node --test` can load it.
 */
import type { HelpSection } from "./help.ts";

/** The help for `/artifacts --help`. `index.ts` passes it to `registerHelp`. */
export const ARTIFACTS_HELP: HelpSection[] = [
  {
    command: "artifacts",
    usage: "review the artifacts sessions wrote",
    title: "Read, approve, reject and comment on the plans, design docs and research notes that wait on your review.",
    rows: [
      { term: "j/k", text: "move one artifact in the list, or one row in the reader" },
      { term: "space/b", text: "page down or up in the list or the reader" },
      { term: "swipe", text: "scroll the list or the reader, as the mouse wheel does" },
      { term: "Enter", text: "read the artifact" },
      { term: "p/P", text: "show the next or previous page of a doc with part pages" },
      { term: "y", text: "approve the artifact" },
      { term: "n", text: "reject the artifact" },
      { term: "ctrl+g", text: "open the artifact in VISUAL or EDITOR" },
      { term: "c", text: "comment on the current line" },
      { term: "f", text: "comment on the whole file" },
      { term: "\\ Enter", text: "a new line in a comment" },
      { term: "r", text: "read every card again, or retry a failed read or send" },
      { term: "e", text: "edit a draft after a failed send" },
      { term: "Esc", text: "back, then close" },
      { term: "", text: "The screen covers the bottom half, so the chat stays in view. The reader shows markdown as the chat does." },
      { term: "", text: "The list shows each artifact a session's card or reports name once, the newest file first, under the session with the newest report." },
      { term: "", text: "It lists a card's artifacts only while the card is a draft or active and waits on you, but not for a pull request review." },
      { term: "", text: "A design doc's part pages have no row. The reader shows them after the main page, and y or n on any page decides the whole doc." },
      { term: "", text: "The list opens at once and fills in as sessions are read. A card read once shows at once the next time, until r." },
      { term: "", text: "An approval, a rejection or a comment goes to the session whose row you picked, with hub send. Its agent answers in its own tab and its next report." },
      { term: "", text: "A green ✓ marks an approved artifact and a red ✗ a rejected one. The next list leaves both out. A rejected file comes back once its agent changes it or one of its part pages." },
      { term: "", text: "A yellow count at the end of the footer's status row, such as 3 art, counts the files the list shows." },
    ],
  },
];
