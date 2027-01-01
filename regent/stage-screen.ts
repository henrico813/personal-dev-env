/**
 * The `/qr` and `/ql` stage screens. The user moves through one
 * stage's cards with vim keys, Enter shows a card's details and
 * Esc closes. `/qt` lists every todo card and starts one. Start with
 * `openStageList` and `openTodoList`.
 */
import { type ExtensionCommandContext, getSelectListTheme } from "@earendil-works/pi-coding-agent";
import { Key, decodeKittyPrintable, matchesKey, SelectList, truncateToWidth } from "@earendil-works/pi-tui";
import { type BoardState, type Exec, describeNoBoard } from "./board.ts";
import { paint } from "./colors.ts";
import { findHubNextKeep } from "./hub-next.ts";
import {
  type StageCard,
  type StageName,
  describeListWarning,
  drawStageDetail,
  drawTodoScreen,
  listStageCards,
  makeTodoScreen,
  moveStageSelection,
  pressTodoKey,
  readTodoCards,
} from "./stage-list.ts";
import { findRunFolder } from "./status-line.ts";

/** Rows of the stage list, so the key hints stay on a 16-line phone screen. */
const LIST_ROWS = 3;

/** What the stage screens ask of the rest of the extension. */
export interface StageActions {
  /** Prints a command's help into the chat, such as `qr` for `/qr --help`. */
  showHelp(command: string): void;
}

/** Lists one stage's cards from the last board read and shows the picked card's details. */
export async function openStageList(
  ctx: ExtensionCommandContext,
  state: BoardState,
  stage: StageName,
  command: string,
  actions: StageActions,
): Promise<void> {
  const board = state.last;
  if (board === null) {
    ctx.ui.notify(describeNoBoard(state), "info");
    return;
  }
  const cards = listStageCards(board, stage);
  const warning = describeListWarning(board, state.error);
  if (cards.length === 0) {
    // An empty list after a failed card read would say no card is in the stage.
    ctx.ui.notify(warning ?? `no ${describeStage(stage).toLowerCase()} cards`, "info");
    return;
  }
  await ctx.ui.custom<void>((tui, theme, _keybindings, done) => {
    let selected = 0;
    let detail: StageCard | null = null;
    const items = cards.map((card, place) => ({
      value: String(place),
      label: `${card.key} ${card.title}`,
    }));
    const list = new SelectList(items, Math.min(items.length, LIST_ROWS), getSelectListTheme());
    list.onSelectionChange = (item) => {
      selected = Number(item.value);
    };
    list.onSelect = (item) => {
      detail = cards[Number(item.value)] ?? null;
    };
    list.onCancel = () => done();
    return {
      render: (width: number): string[] => {
        const cut = (text: string, columns: number) => truncateToWidth(text, columns, "~");
        if (detail !== null) {
          return [...drawStageDetail(detail, stage, width, cut), cut(paint("quiet", "Esc back  q close"), width)];
        }
        const warned = warning === null ? [] : [cut(paint("problem", warning), width)];
        // Plain lines, not a Container of Text parts, so no padding
        // rows push the key hints off a 16-line screen.
        return [
          ...warned,
          theme.fg("accent", `${describeStage(stage)} (${cards.length})`),
          ...list.render(width),
          paint("quiet", "j/k g/G  Enter details  ?  Esc"),
        ];
      },
      invalidate(): void {},
      handleInput(data: string): void {
        const key = decodeKittyPrintable(data) ?? data;
        if (detail !== null) {
          if (matchesKey(data, Key.escape)) detail = null;
          else if (key === "q") done();
        } else if (key === "?") {
          done();
          actions.showHelp(command);
        } else if (matchesKey(data, Key.escape)) {
          // Pi may hold the first Esc as a possible sequence start,
          // so close here instead of relying on the list's cancel.
          done();
        } else if (key === "j" || key === "k" || key === "g" || key === "G") {
          selected = moveStageSelection(selected, key, cards.length);
          list.setSelectedIndex(selected);
        } else {
          list.handleInput(data);
        }
        tui.requestRender();
      },
    };
  });
}

/**
 * Opens `/qt`, every todo card with hub's readiness. The lines and the
 * keys are in stage-list.ts, where tests reach them.
 */
export async function openTodoList(ctx: ExtensionCommandContext, exec: Exec, actions: StageActions): Promise<void> {
  // A board read can take a minute, so say that it runs.
  ctx.ui.notify("reading the todo cards...", "info");
  const { cards, queue, error } = await readTodoCards(exec);
  if (error !== null) {
    ctx.ui.notify(`cards not read: ${error}`, "info");
    return;
  }
  if (cards.length === 0) {
    ctx.ui.notify("no todo cards", "info");
    return;
  }
  // Starts go to the run folder the status line shows, since hub's own search can pick an auto run.
  const run = findRunFolder(findHubNextKeep().command, process.env.HUB_RUN);
  const screen = makeTodoScreen(cards, run, queue);
  await ctx.ui.custom<void>((tui, theme, _keybindings, done) => ({
    render: (width: number): string[] => {
      const cut = (text: string, columns: number) => truncateToWidth(text, columns, "~");
      const lines = drawTodoScreen(screen, width, cut);
      // The last of several lines is the key hint, except while a start runs, and the list's first line is its heading.
      const hasSeveralLines = lines.length > 1;
      const isStarting = screen.view.kind === "starting";
      const hint = hasSeveralLines && !isStarting ? [paint("quiet", lines.pop() ?? "")] : [];
      const heading = screen.view.kind === "list" ? [theme.fg("accent", lines.shift() ?? "")] : [];
      return [...heading, ...lines, ...hint];
    },
    invalidate(): void {},
    handleInput(data: string): void {
      const typed = decodeKittyPrintable(data) ?? data;
      const key = matchesKey(data, Key.escape) ? "escape" : matchesKey(data, Key.enter) ? "enter" : typed;
      // A key that reads the model or starts a card ends later, so the screen closes from the promise.
      void pressTodoKey(screen, key, exec, () => tui.requestRender()).then((outcome) => {
        if (outcome === "stay") return;
        done();
        if (outcome === "help") actions.showHelp("qt");
      });
    },
  }));
}

/** The stage's name as a screen heading, such as `In review`. */
function describeStage(stage: StageName): string {
  return stage === "in-review" ? "In review" : "Active";
}
