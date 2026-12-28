/**
 * The help sections for `/q`, `/qq`, `/qr`, `/ql`, `/qt` and the board
 * strip's legend. Kept apart from `answer-path.ts`, which needs Pi,
 * so plain `node --test` can load them.
 */
import { paint } from "./colors.ts";
import type { HelpSection } from "./help.ts";

/** Help for `/q`, `/qq`, `/qr`, `/ql`, `/qt` and the strip, in the words their screens show. */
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
    command: "qq",
    usage: "pick a question from a list, then answer it",
    title: "/qq: pick a question from a list, then answer it",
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
    command: "qr",
    usage: "list the in-review cards",
    title: "/qr: list the in-review cards",
    rows: [
      { term: "", text: "Enter shows a card's details and its newest next step. Esc goes back from details, or closes the list." },
      { term: "j k", text: "move through the cards" },
      { term: "g G", text: "first or last card" },
      { term: "Enter", text: "show a card's details" },
      { term: "q", text: "close from details" },
      { term: "?", text: "close, and print this help" },
      { term: "Esc", text: "go back, or close" },
    ],
  },
  {
    command: "ql",
    usage: "list the active cards",
    title: "/ql: list the active cards",
    rows: [
      { term: "", text: "Enter shows a card's details and its newest next step. Esc goes back from details, or closes the list." },
      { term: "j k", text: "move through the cards" },
      { term: "g G", text: "first or last card" },
      { term: "Enter", text: "show a card's details" },
      { term: "q", text: "close from details" },
      { term: "?", text: "close, and print this help" },
      { term: "Esc", text: "go back, or close" },
    ],
  },
  {
    command: "qt",
    usage: "list the todo cards and start one",
    title: "/qt: list the todo cards and start one",
    rows: [
      { term: "", text: 'Each row starts with the readiness hub gives the card. "rdy" is ready, "wait" waits on another card, and "crit" needs criteria. s reads the model, which can take a minute, and shows a confirm line with the card, project and model. Only Enter on that line starts the card, and only a second after the line shows.' },
      { term: "j k", text: "move through the cards" },
      { term: "g G", text: "first or last card" },
      { term: "Enter", text: "show a card's project and first criterion; on the confirm line, start the card" },
      { term: "s", text: "read the model and ask to start the card" },
      { term: "?", text: "close, and print this help" },
      { term: "Esc", text: "cancel, go back, or close" },
    ],
  },
  {
    command: "qu",
    usage: "list all that waits on you",
    title: "/qu: list all that waits on you",
    rows: [
      { term: "", text: "Lists the approval requests that wait on you, each in-review card's next step, how many questions wait, and each session that waits in its tab with why. Each line is cut at 40 columns." },
    ],
  },
  {
    title: "Board strip, away row:",
    rows: [
      { term: paint("held", "away 10:22"), text: "on top after hub away, with the date when it began on an earlier day; the rows below move down one and the oldest event hides until hub back" },
    ],
  },
  {
    title: "Board strip, row 1:",
    rows: [
      { term: `/q ${paint("waits", "3")}`, text: "questions that wait on you, the ones /q lists" },
      { term: `tab ${paint("waits", "2")}`, text: "sessions that wait in their tabs, blocked or marked needs you; /qu names them" },
      { term: "act 5/8", text: "ACTIVE: 5 cards, max 8" },
      { term: "rev 6/6", text: "IN REVIEW: 6, max 6" },
      { term: paint("problem", "!"), text: "a pull request fails a check" },
      { term: "", text: "From 80 columns it uses hub board's words, such as active 5, max 8 and in review 6, max 6, and nothing waits on you when both counts are 0." },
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
