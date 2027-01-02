/**
 * The help for `/artifacts`. Kept apart from `artifact-viewer.ts`, which
 * needs Pi, so plain `node --test` can load it.
 */
import type { HelpSection } from "./help.ts";

/** The help for `/artifacts --help`. `index.ts` passes it to `registerHelp`. */
export const ARTIFACTS_HELP: HelpSection[] = [
  {
    command: "artifacts",
    usage: "review text artifacts agents added",
    title: "Read, approve, reject and comment on any text or file an agent added with hub artifacts add.",
    rows: [
      { term: "j/k", text: "move one artifact in the list, or one row in the reader" },
      { term: "space/b", text: "page down or up in the list or the reader" },
      { term: "swipe", text: "scroll the list or the reader, as the mouse wheel does" },
      { term: "Enter", text: "read the artifact" },
      { term: "p/P", text: "show the next or previous page of a multi-page doc" },
      { term: "y", text: "approve the artifact and return to the list" },
      { term: "n", text: "reject the artifact and return to the list" },
      { term: "ctrl+g", text: "open the artifact in VISUAL or EDITOR" },
      { term: "c", text: "comment on the current line" },
      { term: "f", text: "comment on the whole file" },
      { term: "\\ Enter", text: "a new line in a comment" },
      { term: "r", text: "reload the list, or retry a failed read or send" },
      { term: "e", text: "edit a draft after a failed send" },
      { term: "Esc", text: "back, then close" },
      { term: "", text: "The screen covers the bottom half, so the chat stays in view. Diffs show in diff colors, code wraps verbatim and markdown renders like chat." },
      { term: "", text: "Any agent puts plans, diffs, PR text, cards, design docs, research notes or other text here with hub artifacts add. The newest item comes first." },
      { term: "", text: "Worker artifacts send answers with hub send. Hub artifacts and gone workers deliver straight to the hub chat." },
      { term: "", text: "A green ✓ marks an approved artifact and a red ✗ a rejected one. Decisions save in hub's locked store, return to the list with a notice and refresh at once. Decided rows stay marked until /artifacts closes or you press r. A rejected file returns once changed or re-added." },
      { term: "", text: "A yellow count at the end of the footer's status row, such as 3 art, counts the readable artifacts waiting on review." },
    ],
  },
];
