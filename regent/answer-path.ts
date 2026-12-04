/**
 * Wires the answer path into Pi. A timer reads the board, the strip and
 * an open `/q` screen redraw, the user picks an answer in `/q` or `/ql`,
 * `saveAnswer` saves it, `sendAnswerMessage` tells the hub agent, and a
 * new read follows. Start with `registerAnswerPath`.
 */
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { truncateToWidth } from "@earendil-works/pi-tui";
import { openAnswerList } from "./answer-list.ts";
import { type AnswerActions, openAnswerScreen, registerAnswerLine } from "./answer-screen.ts";
import { PROMPT_LINE, saveAnswer, sendAnswerMessage } from "./answers.ts";
import { type BoardState, drawStrip, type Exec, hideSaved, makeBoardState, readBoard } from "./board.ts";

/** How long the timer waits after a board read ends before the next. */
const READ_GAP_MS = 30_000;

/** Registers the board strip, `/q`, `/ql`, the answer line and the prompt line. */
export function registerAnswerPath(pi: ExtensionAPI): void {
  // After a reload or a new session, the old `pi.exec` throws at once.
  const exec: Exec = async (command, args, options) => {
    try {
      return await pi.exec(command, args, options);
    } catch (error) {
      return { stdout: "", stderr: String(error), code: 1, killed: false };
    }
  };
  let redrawStrip = (): void => {};
  const state = makeBoardState((read) => {
    redrawStrip();
    read.screen?.refresh();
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
    handler: (_args, ctx) => openAnswerScreen(ctx, state, actions),
  });
  pi.registerCommand("ql", {
    description: "Answer a waiting question from a list",
    handler: (_args, ctx) => openAnswerList(ctx, state, actions),
  });
  registerAnswerLine(pi);
  pi.on("before_agent_start", (event) => ({ systemPrompt: `${event.systemPrompt}\n\n${PROMPT_LINE}` }));
}

/** Sets the two-line strip above the input, and returns its redraw. */
function showStrip(ctx: ExtensionContext, state: BoardState): () => void {
  let redraw = (): void => {};
  ctx.ui.setWidget("hub-board", (tui, theme) => {
    redraw = () => tui.requestRender();
    return {
      render: (width: number) =>
        drawStrip(state, width, (kind, text) => theme.fg(kind, text), (text, columns) => truncateToWidth(text, columns, "~")),
      invalidate: () => {},
    };
  });
  return () => redraw();
}
