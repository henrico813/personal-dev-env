/**
 * The `/qr` and `/ql` stage screens. The user moves through one
 * stage's cards with vim keys, Enter shows a card's details and
 * Esc closes. Start with `openStageList`.
 */
import { type ExtensionCommandContext, getSelectListTheme } from "@earendil-works/pi-coding-agent";
import { Key, decodeKittyPrintable, matchesKey, SelectList, truncateToWidth } from "@earendil-works/pi-tui";
import type { Exec } from "./board.ts";
import { paint } from "./colors.ts";
import {
  type StageCard,
  type StageName,
  drawStageDetail,
  moveStageSelection,
  readStageCards,
} from "./stage-list.ts";

/** Rows of the stage list, so the key hints stay on a 16-line phone screen. */
const LIST_ROWS = 3;

/** What the stage screens ask of the rest of the extension. */
export interface StageActions {
  /** Prints a command's help into the chat, such as `qr` for `/qr --help`. */
  showHelp(command: string): void;
}

/** Lists one stage's cards and shows the picked card's details. */
export async function openStageList(
  ctx: ExtensionCommandContext,
  exec: Exec,
  stage: StageName,
  command: string,
  actions: StageActions,
): Promise<void> {
  const { cards, error } = await readStageCards(exec, stage);
  if (error !== null) {
    ctx.ui.notify(`cards not read: ${error}`, "info");
    return;
  }
  if (cards.length === 0) {
    ctx.ui.notify(`no ${describeStage(stage).toLowerCase()} cards`, "info");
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
        if (detail !== null) {
          const cut = (text: string, columns: number) => truncateToWidth(text, columns, "~");
          return [...drawStageDetail(detail, stage, width, cut), cut(paint("quiet", "Esc back  q close"), width)];
        }
        // Plain lines, not a Container of Text parts, so no padding
        // rows push the key hints off a 16-line screen.
        return [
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

/** The stage's name as a screen heading, such as `In review`. */
function describeStage(stage: StageName): string {
  return stage === "in-review" ? "In review" : "Active";
}
