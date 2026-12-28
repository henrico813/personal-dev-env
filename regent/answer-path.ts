/**
 * Wires the answer path into Pi. A timer reads the board, the strip, an
 * open `/q` screen and the hub's sidebar count follow, the user picks an
 * answer in `/q` or `/qq`, `saveAnswer` saves it, `sendAnswerMessage`
 * tells the hub agent, and a new read follows. `/qr` and `/ql` list the
 * in-review and active cards. `/qt` lists the todo cards and starts
 * one. `/qu` lists all that waits on the user.
 * Start with `registerAnswerPath`.
 */
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { truncateToWidth } from "@earendil-works/pi-tui";
import { openAnswerList } from "./answer-list.ts";
import { type AnswerActions, openAnswerScreen, registerAnswerLine } from "./answer-screen.ts";
import { PROMPT_LINE, saveAnswer, sendAnswerMessage } from "./answers.ts";
import {
  type BoardState,
  drawStrip,
  type Exec,
  hideSaved,
  describeQuestionCount,
  describeWaitingSessions,
  makeBoardState,
  readBoard,
  showWaitingCount,
} from "./board.ts";
import { paint } from "./colors.ts";
import { isHelpRequest, showHelp } from "./help.ts";
import { drawQueue, readQueue } from "./queue.ts";
import { openStageList, openTodoList } from "./stage-screen.ts";

/** The chat entry `/qu` appends. Like help, it never reaches the model. */
const QUEUE_ENTRY = "regent-queue";

/** How long the timer waits after a board read ends, as hub board waits. */
const READ_GAP_MS = 10_000;

/**
 * Registers the board strip, `/q`, `/qq`, `/qr`, `/ql`, `/qt`, the answer
 * line and the prompt line. Their help is `ANSWER_HELP` in
 * answer-help.ts.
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
  const actions: AnswerActions = {
    async saveAndTellHub(question, pick) {
      let outcome = await saveAnswer(exec, question, pick);
      if (outcome.kind !== "kept") {
        hideSaved(state, question);
        const note = outcome.kind === "saved-with-note" ? outcome.note : null;
        try {
          sendAnswerMessage(pi, question, pick, note);
        } catch (error) {
          // A stale `pi` throws after a reload, but the card holds the answer all the same.
          const unsent = `the hub agent was not told (${String(error)}); tell it`;
          outcome = { kind: "saved-with-note", note: note === null ? `saved, but ${unsent}` : `${note}; ${unsent}` };
        }
      }
      void readBoard(exec, state);
      return outcome;
    },
    readBoardNow: () => void readBoard(exec, state),
    showHelp: (command) => showHelp(pi, command),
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
    description: "Answer waiting questions, one per screen",
    handler: async (args, ctx) => {
      if (isHelpRequest(args)) return showHelp(pi, "q");
      await openAnswerScreen(ctx, state, actions);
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
      await openStageList(ctx, exec, "in-review", "qr", actions);
      redrawStrip(true);
    },
  });
  pi.registerCommand("ql", {
    description: "List the active cards",
    handler: async (args, ctx) => {
      if (isHelpRequest(args)) return showHelp(pi, "ql");
      await openStageList(ctx, exec, "active", "ql", actions);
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
  pi.registerEntryRenderer<{ lines: string[] }>(QUEUE_ENTRY, (entry) => ({
    render: (width: number) => drawQueue(entry.data?.lines ?? [], width, (text, columns) => truncateToWidth(text, columns, "~")),
    invalidate(): void {},
  }));
  pi.registerCommand("qu", {
    description: "List all that waits on you",
    handler: async (args) => {
      if (isHelpRequest(args)) return showHelp(pi, "qu");
      const waits = [describeQuestionCount(state), ...describeWaitingSessions(state)];
      pi.appendEntry(QUEUE_ENTRY, { lines: await readQueue(exec, waits) });
    },
  });
  registerAnswerLine(pi);
  pi.on("before_agent_start", (event) => ({ systemPrompt: `${event.systemPrompt}\n\n${PROMPT_LINE}` }));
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
