/**
 * The help sections for `/q`, `/ql` and the board strip's legend. Kept
 * apart from `answer-path.ts`, which needs Pi, so plain `node --test`
 * can load them.
 */
import { paint } from "./colors.ts";
import type { HelpSection } from "./help.ts";

/** Help for `/q`, `/ql` and the strip, in the words their screens show. */
export const ANSWER_HELP: HelpSection[] = [
  {
    command: "q",
    usage: "answer questions, one a screen",
    title: "/q: answer waiting questions, one a screen",
    rows: [
      { term: "", text: "Pick a choice, then press Enter to save it. Saving... shows while it saves, and not saved: says why an answer was kept." },
      { term: "a b c", text: "pick that choice" },
      { term: "1 2 3", text: "pick by place, so 2 picks b" },
      { term: "Enter", text: "pick the (rec) choice, or save a pick" },
      { term: "t", text: "type an answer" },
      { term: "n p", text: "next or previous question" },
      { term: "Up Down", text: "scroll the question" },
      { term: "r", text: "read the board again" },
      { term: "?", text: "close, and print this help" },
      { term: "Esc", text: "go back, or close" },
    ],
  },
  {
    command: "ql",
    usage: "pick a question from a list, then answer it",
    title: "/ql: pick a question from a list, then answer it",
    rows: [
      { term: "", text: "After the question, pick a choice or Type an answer, then Yes saves it." },
      { term: "j k", text: "pick a question" },
      { term: "Up Down", text: "pick a question" },
      { term: "Enter", text: "answer it" },
      { term: "?", text: "close, and print this help" },
      { term: "Esc", text: "go back" },
    ],
  },
  {
    command: "qu",
    usage: "list all that waits on you",
    title: "/qu: list all that waits on you",
    rows: [
      { term: "", text: "Lists the approval requests that wait on you, each in-review card's next step, and how many questions wait. Each line is cut at 40 columns." },
    ],
  },
  {
    title: "Board strip, row 1:",
    rows: [
      { term: `${paint("waits", "3")} wait on you`, text: "WAITING ON YOU: cards with a question or a worker that waits on you" },
      { term: "act 5/8", text: "ACTIVE: 5 cards, max 8" },
      { term: "rev 6/6", text: "IN REVIEW: 6, max 6" },
      { term: paint("problem", "!"), text: "a pull request fails a check" },
      { term: "", text: "From 80 columns it uses hub board's words, such as active 5, max 8 and in review 6, max 6." },
    ],
  },
  {
    title: "Board strip, row 2:",
    rows: [{ term: "", text: "a failed read or the first problem, in red; else the newest waiting question; else the read time." }],
  },
  {
    title: "Board strip, rows 3 to 6:",
    rows: [{ term: "", text: "the four newest events, as on SINCE YOU LEFT." }],
  },
];
