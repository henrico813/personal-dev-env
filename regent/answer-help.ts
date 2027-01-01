/**
 * The help sections for `/q`, `/qq`, `/qr`, `/ql`, `/qt`, `/qa`, `/qg`,
 * `/board` and the board strip's legend. Kept apart from
 * `answer-path.ts`, which needs Pi, so plain `node --test` can load them.
 */
import { paint } from "./colors.ts";
import type { HelpSection } from "./help.ts";

/** Help for `/q`, `/qq`, `/qr`, `/ql`, `/qt`, `/qa`, `/qg`, `/board` and the strip, in the words their screens show. */
export const ANSWER_HELP: HelpSection[] = [
  {
    command: "q",
    usage: "go through all that waits, one a screen",
    title: "/q: all that waits on you, one a screen",
    rows: [
      { term: "", text: "Each wait of hub waiting gets a screen. On a card or session question, pick a choice, then press Enter to save it. Saving... shows while it saves, and not saved: says why an answer was kept. Any other wait shows its text and the key or command that acts on it, such as pde-pr-approve for an approval, which /qa runs in this pane. Enter on a proposal opens it in /qg." },
      { term: "a b c", text: "pick that choice" },
      { term: "1 2 3", text: "pick by place, so 2 picks b" },
      { term: "Enter", text: "pick the (rec) choice, or save a pick; on a proposal, open /qg" },
      { term: "t", text: "type an answer" },
      { term: "g", text: "go to the session's tab, with hub go" },
      { term: "x", text: "end a flag wait; Enter runs hub unflag, Esc keeps it" },
      { term: "h l", text: "previous or next wait; Left and Right do too" },
      { term: "j k", text: "scroll the question; Up and Down do too" },
      { term: "/", text: "search the waits by card, title or text; Enter keeps the search, Esc clears it" },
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
      { term: "", text: "After the question, pick a choice or Type an answer, then Yes saves it. The list then shows again with the questions that still wait. Esc or No on a question goes back to the list too. A line that starts not saved: says why an answer was kept. The list follows the board while it is open. With no question it says so and stays open. /q shows the other waits." },
      { term: "j k", text: "pick a question" },
      { term: "Up Down", text: "pick a question" },
      { term: "Enter", text: "answer it" },
      { term: "/", text: "search by card, title or text; Enter keeps the search, Esc clears it" },
      { term: "?", text: "close, and print this help" },
      { term: "Esc", text: "go back to the list, or close" },
    ],
  },
  {
    command: "qr",
    usage: "list the in-review cards",
    title: "/qr: list the in-review cards",
    rows: [
      { term: "", text: "Enter shows a card's details and its next step, in the hub's words. Esc goes back from details, or closes the list. A red line on top says when the list is old or may lack cards, such as board not read since 15:06: no vault." },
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
      { term: "", text: "Enter shows a card's details and its next step, in the hub's words. Esc goes back from details, or closes the list. A red line on top says when the list is old or may lack cards, such as board not read since 15:06: no vault." },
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
    command: "qa",
    usage: "list the approval requests and open one",
    title: "/qa: list approval requests, open one",
    rows: [
      { term: "", text: "Each row is a pending request's time left, such as 3h12m, then its summary. The line under the list names the selected request and the session that filed it. Enter hands this pane to pde-pr-approve, which shows the request, then asks you to type yes or no. Regent passes only the ID and never answers for you. Then the list is read again, with a line if the command failed, and closes when nothing is pending." },
      { term: "j k", text: "move through the requests" },
      { term: "g G", text: "first or last request" },
      { term: "Enter", text: "run pde-pr-approve for the request" },
      { term: "r", text: "read the requests again" },
      { term: "?", text: "close, and print this help" },
      { term: "Esc", text: "close" },
    ],
  },
  {
    command: "qg",
    usage: "accept, edit or decline suggested cards",
    title: "/qg: suggested cards and rewrites, one a screen",
    rows: [
      { term: "", text: "Each proposal hub groom saved gets a screen: the card, or [NEW CARD] for a suggested new card, its title, then the suggested Context, the evidence, the criteria and the checks. A decision runs after Enter on its confirm line, or at once on y or n after accepting a rewrite. Accept writes only the Context and criteria, so a rewrite of a card keeps its title; rename the card with card set. Accept refuses when the card changed since the proposal, and the proposal then leaves the list." },
      { term: "a", text: "accept; a rewrite then asks Move KEY to todo? y/n, where y moves the card to todo, n keeps the draft and Esc goes back. A new card stays a draft" },
      { term: "e", text: "edit the text in $VISUAL or $EDITOR, then save it with hub proposal edit" },
      { term: "x", text: "decline; type the reason, then Enter" },
      { term: "d", text: "show the card's present draft, or the proposal again" },
      { term: "n p", text: "next or previous proposal; h l, Left and Right do too" },
      { term: "j k", text: "scroll the text; Up and Down do too" },
      { term: "r", text: "read the proposals again" },
      { term: "?", text: "close, and print this help" },
      { term: "Esc", text: "go back, or close" },
    ],
  },
  {
    command: "board",
    usage: "show all that waits and every card in work",
    title: "/board: all that waits, every card in work",
    rows: [
      { term: "", text: "Prints four blocks from the last board read at once, with no command run. NEEDS YOU lists what waits on you, with reviews as one row, ACTIVE and IN REVIEW each card with its next step, and QUEUE the first ready cards. Each line is cut at 40 columns. /qt, which the last QUEUE row names, lists every todo card. A ref row counts the proposals, which /qg opens." },
      { term: "", text: "A NEEDS YOU row starts with ! for a fault, apv for an approval, Q3 for question 3, tab for a session that waits in its tab, card for a card whose step is yours, rev for reviews or ref for proposals. The words below start a card's row." },
      { term: "wkr", text: "a worker holds the card" },
      { term: "none", text: "no worker holds it; start one" },
      { term: "!", text: "on a card, its pull request fails a check" },
      { term: "ok", text: "its pull request waits for review" },
      { term: "you", text: "the step is yours; the hub's word for it, such as check_stalled, follows" },
      { term: "-", text: "the step is an agent's, also in the hub's word" },
      { term: "rdy", text: "a todo card ready to start" },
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
      { term: `${paint("waits", "9")} wait /q`, text: "all that waits on you, such as questions, approvals and sessions in their tabs; /board lists each" },
      { term: "apv 1", text: "approval requests that wait, shown above 0; /qa lists them" },
      { term: "act 5/8", text: "ACTIVE: 5 cards, max 8" },
      { term: "rev 6/6", text: "IN REVIEW: 6, max 6" },
      { term: paint("problem", "!"), text: "a pull request fails a check" },
      { term: "q 12", text: "todo cards ready to start" },
      { term: "", text: "A row too wide for the screen drops /q, then the dots, then the limits. From 80 columns it uses hub board's words when they fit, such as 2 wait on you (/q) and 12 ready." },
    ],
  },
  {
    title: "Board strip, row 2:",
    rows: [{ term: "", text: "a failed read or the first problem, in red; else the newest wait, such as tab docs-fix needs the API key; else the read time." }],
  },
  {
    title: "Board strip, rows 3 to 6:",
    rows: [{ term: "", text: "the four newest events, as on SINCE YOU LEFT." }],
  },
];
