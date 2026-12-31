/**
 * Wires the answer path into Pi. A timer reads the board, the strip, an
 * open `/q` or `/qq` screen and the hub's sidebar count follow, the
 * user picks an answer in `/q` or `/qq`, `saveAnswer` or
 * `saveSessionAnswer` saves it, `sendAnswerMessage` tells the hub
 * agent, and a new read follows. `/q` also runs `hub go` and
 * `hub unflag` through `actOnWait`. `/qr` and `/ql` list the in-review
 * and active cards. `/qt` lists every todo card and starts one. `/qa`
 * lists the pending approval requests and runs the approval command
 * for one. `/qg` shows each waiting proposal and runs the user's
 * accept, edit or decline, and `/q` opens it on a proposal wait.
 * `/board` prints all that waits on the user and every open card.
 * Start with `registerAnswerPath`.
 */
import { spawnSync } from "node:child_process";
import { rmSync } from "node:fs";
import { homedir } from "node:os";
import type { ExtensionAPI, ExtensionCommandContext, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { truncateToWidth } from "@earendil-works/pi-tui";
import { openAnswerList } from "./answer-list.ts";
import { type AnswerActions, openAnswerScreen, registerAnswerLine } from "./answer-screen.ts";
import { openApprovalList } from "./approval-screen.ts";
import { actOnWait, type PickedAnswer, PROMPT_LINE, saveAnswer, type SaveOutcome } from "./answers.ts";
import { saveSessionAnswer, sendAnswerMessage } from "./answers.ts";
import {
  type BoardState,
  drawStrip,
  type Exec,
  hideSaved,
  hideWait,
  makeBoardState,
  type Question,
  readBoard,
  type SessionQuestion,
  showWaitingCount,
} from "./board.ts";
import { paint } from "./colors.ts";
import { isHelpRequest, showHelp } from "./help.ts";
import { openProposalScreen, type ProposalActions, type ProposalStart } from "./proposal-screen.ts";
import { decideProposal, type Editor, makeEditFolder, pickEditor, runEditor, writeEditCopy } from "./proposals.ts";
import { cutBoardEntry, drawBoardEntry } from "./queue.ts";
import { openStageList, openTodoList } from "./stage-screen.ts";

/**
 * The chat entry `/board` appends, which like help never reaches the
 * model. The type keeps an older name, so entries saved in earlier
 * sessions still draw.
 */
const BOARD_ENTRY = "regent-queue";

/** How long the timer waits after a board read ends, as hub board waits. */
const READ_GAP_MS = 10_000;

/**
 * Registers the board strip, `/q`, `/qq`, `/qr`, `/ql`, `/qt`, `/qa`,
 * `/qg`, `/board`, the answer line and the prompt line. Their help is
 * `ANSWER_HELP` in answer-help.ts.
 */
export function registerAnswerPath(pi: ExtensionAPI): void {
  // After a reload or a new session, the old `pi.exec` throws at once.
  const exec: Exec = async (command, args, options) => {
    try {
      return await pi.exec(command, args, options);
    } catch (error) {
      return { stdout: "", stderr: String(error), code: 1, killed: false };
    }
  };
  let redrawStrip = (_full?: boolean): void => {};
  const state = makeBoardState((read) => {
    redrawStrip();
    read.screen?.refresh();
    void showWaitingCount(exec, read);
  });
  /** Sends the answer message of a saved answer, and adds a note to `saved` when it could not. */
  const tellHub = (question: Question | SessionQuestion, pick: PickedAnswer, saved: SaveOutcome): SaveOutcome => {
    const note = saved.kind === "saved-with-note" ? saved.note : null;
    try {
      sendAnswerMessage(pi, question, pick, note);
      return saved;
    } catch (error) {
      // A stale `pi` throws after a reload, but the card or the wait log holds the answer all the same.
      const unsent = `the hub agent was not told (${String(error)}); tell it`;
      return { kind: "saved-with-note", note: note === null ? `saved, but ${unsent}` : `${note}; ${unsent}` };
    }
  };
  const actions: AnswerActions = {
    async saveAndTellHub(question, pick) {
      let outcome = await saveAnswer(exec, question, pick);
      if (outcome.kind !== "kept") {
        hideSaved(state, question);
        outcome = tellHub(question, pick, outcome);
      }
      void readBoard(exec, state);
      return outcome;
    },
    async saveSessionAndTellHub(question, pick) {
      let outcome = await saveSessionAnswer(exec, question, pick);
      if (outcome.kind !== "kept") {
        hideWait(state, question.id);
        outcome = tellHub(question, pick, outcome);
      }
      void readBoard(exec, state);
      return outcome;
    },
    async runWaitKey(wait, key) {
      const result = await actOnWait(wait, key, exec);
      if (result.ok && result.reread) hideWait(state, wait.id);
      if (result.reread) void readBoard(exec, state);
      return result;
    },
    readBoardNow: () => void readBoard(exec, state),
    showHelp: (command) => showHelp(pi, command),
  };
  const proposalActions: ProposalActions = {
    exec,
    readBoardNow: actions.readBoardNow,
    showHelp: actions.showHelp,
  };

  // Each session start bumps `session`, so an older loop stops.
  let session = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const keepReading = async (mine: number): Promise<void> => {
    await readBoard(exec, state);
    if (mine === session) timer = setTimeout(() => void keepReading(mine), READ_GAP_MS);
  };
  pi.on("session_start", (_event, ctx) => {
    if (!ctx.hasUI) return;
    redrawStrip = showStrip(ctx, state);
    state.stopped = false;
    session += 1;
    clearTimeout(timer);
    void keepReading(session);
  });
  pi.on("session_shutdown", () => {
    state.stopped = true;
    session += 1;
    clearTimeout(timer);
  });

  pi.registerCommand("q", {
    description: "Go through all that waits on you, one per screen",
    handler: async (args, ctx) => {
      if (isHelpRequest(args)) return showHelp(pi, "q");
      const proposal = await openAnswerScreen(ctx, state, actions);
      if (proposal !== null) await reviewProposals(ctx, proposalActions, proposal);
      // Pi leaves the screen blank after a full-height screen closes, until the next redraw.
      redrawStrip(true);
    },
  });
  pi.registerCommand("qq", {
    description: "Answer a waiting question from a list",
    handler: async (args, ctx) => {
      if (isHelpRequest(args)) return showHelp(pi, "qq");
      await openAnswerList(ctx, state, actions);
      redrawStrip(true);
    },
  });
  pi.registerCommand("qr", {
    description: "List the in-review cards",
    handler: async (args, ctx) => {
      if (isHelpRequest(args)) return showHelp(pi, "qr");
      await openStageList(ctx, state, "in-review", "qr", actions);
      redrawStrip(true);
    },
  });
  pi.registerCommand("ql", {
    description: "List the active cards",
    handler: async (args, ctx) => {
      if (isHelpRequest(args)) return showHelp(pi, "ql");
      await openStageList(ctx, state, "active", "ql", actions);
      redrawStrip(true);
    },
  });
  pi.registerCommand("qt", {
    description: "List the todo cards and start one",
    handler: async (args, ctx) => {
      if (isHelpRequest(args)) return showHelp(pi, "qt");
      await openTodoList(ctx, exec, actions);
      redrawStrip(true);
    },
  });
  // A command and not a tool, so no tool call of the model opens /qa.
  pi.registerCommand("qa", {
    description: "List the approval requests and open one",
    handler: async (args, ctx) => {
      if (isHelpRequest(args)) return showHelp(pi, "qa");
      await openApprovalList(ctx, exec, actions);
      redrawStrip(true);
    },
  });
  pi.registerCommand("qg", {
    description: "Accept, edit or decline suggested cards and rewrites",
    handler: async (args, ctx) => {
      if (isHelpRequest(args)) return showHelp(pi, "qg");
      await reviewProposals(ctx, proposalActions, null);
      redrawStrip(true);
    },
  });
  pi.registerEntryRenderer<{ lines: string[] }>(BOARD_ENTRY, (entry) => ({
    render: (width: number) => cutBoardEntry(entry.data?.lines ?? [], width, (text, columns) => truncateToWidth(text, columns, "~")),
    invalidate(): void {},
  }));
  pi.registerCommand("board", {
    description: "Show all that waits on you and every card in work",
    handler: async (args) => {
      if (isHelpRequest(args)) return showHelp(pi, "board");
      pi.appendEntry(BOARD_ENTRY, { lines: drawBoardEntry(state, (text, columns) => truncateToWidth(text, columns, "~")) });
    },
  });
  registerAnswerLine(pi);
  pi.on("before_agent_start", (event) => ({ systemPrompt: `${event.systemPrompt}\n\n${PROMPT_LINE}` }));
}

/**
 * Opens /qg on the proposal with ID `first`, or on the first proposal
 * when `first` is null, until the user closes it. After `e` it hands the
 * terminal to the editor on an edit copy, saves the copy with `hub
 * proposal edit`, and opens /qg again on that proposal with the result
 * on its last row. A refused edit keeps its copy, so `e` opens the
 * user's own text again. The folder of edit copies is removed when /qg
 * closes.
 */
async function reviewProposals(ctx: ExtensionCommandContext, actions: ProposalActions, first: string | null): Promise<void> {
  let start: ProposalStart = { id: first, last: null };
  let folder: string | null = null;
  try {
    for (;;) {
      const closing = await openProposalScreen(ctx, actions, start);
      if (closing.kind === "closed") return;
      const { proposal } = closing;
      folder ??= makeEditFolder(homedir());
      const file = writeEditCopy(folder, proposal);
      const editorLine = await editInTerminal(ctx, pickEditor(process.env), file);
      const last = editorLine === null ? await decideProposal(proposal, { kind: "edit", file }, actions.exec) : { ok: false, line: editorLine, reread: false };
      if (last.ok) rmSync(file, { force: true });
      start = { id: proposal.id, last };
    }
  } finally {
    if (folder !== null) rmSync(folder, { recursive: true, force: true });
  }
}

/**
 * Runs `editor` on `file` on Pi's terminal, and returns the line to
 * show after it, or null when the editor exited 0. The run sits in a new
 * screen's factory, as in Pi's interactive-shell example, and never in a
 * key handler, since `tui.stop` ends the input reader that calls the
 * handler. Pi drops the empty screen it returns at once, since `done`
 * already ran.
 */
function editInTerminal(ctx: ExtensionCommandContext, editor: Editor, file: string): Promise<string | null> {
  return ctx.ui.custom<string | null>((tui, _theme, _keybindings, done) => {
    const line = runEditor({
      stop: () => tui.stop(),
      start: () => {
        tui.start();
        tui.requestRender(true);
      },
      write: (text) => process.stdout.write(text),
      spawn: spawnSync,
    }, editor, file);
    done(line);
    return { render: () => [], invalidate: () => {} };
  });
}

/**
 * Sets the six-row strip above the input, and returns its redraw. A
 * full redraw draws the whole screen again, not only what changed.
 */
function showStrip(ctx: ExtensionContext, state: BoardState): (full?: boolean) => void {
  let redraw = (_full?: boolean): void => {};
  ctx.ui.setWidget("hub-board", (tui) => {
    redraw = (full) => tui.requestRender(full);
    return {
      render: (width: number) => drawStrip(state, width, paint, (text, columns) => truncateToWidth(text, columns, "~")),
      invalidate: () => {},
    };
  });
  return (full) => redraw(full);
}
