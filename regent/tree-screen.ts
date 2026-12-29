/**
 * Draws Pi's `/tree` screen over the whole terminal. Pi's own screen
 * takes the input's place, below the chat and the board strip, and
 * sizes its list once. A phone with its keyboard up then cuts off the
 * selected row. Regent leaves that screen and its keys as they are,
 * and draws a cover over it, an overlay that shows its search line
 * and list on the whole terminal. Start with `registerTreeScreen`.
 */
import { type ExtensionAPI, type ExtensionUIContext, TreeSelectorComponent } from "@earendil-works/pi-coding-agent";
import { type Component, Container, type Focusable, type TUI } from "@earendil-works/pi-tui";
import { countTreeRows, fillTreeScreen } from "./tree-rows.ts";

/**
 * How many children the tree screen of Pi 1.10.0 has, and where four
 * of them sit. Check them against Pi's `tree-selector.js` when
 * `pde-installer/package.json` pins another Pi version.
 */
const CHILD_COUNT = 11;
const KEY_HELP_PLACE = 3;
const SEARCH_LINE_PLACE = 4;
const LIST_BOX_PLACE = 7;
const LABEL_BOX_PLACE = 8;

/** The parts of Pi's tree screen that the cover draws. */
interface TreeParts {
  keyHelp: Component;
  searchLine: Component;
  /** Draws the list, or nothing while the user types a label. */
  listBox: Component;
  /** Draws the label box while the user types a label, and nothing at other times. */
  labelBox: Component;
}

/** Pi's tree list as the cover sizes it. Pi's types mark the row count private and give it no setter. */
interface SizableTreeList {
  maxVisibleLines: number;
}

/**
 * Makes each tree screen Pi opens draw over the whole terminal,
 * whether `/tree`, a double Escape or a key opened it.
 */
export function registerTreeScreen(pi: ExtensionAPI): void {
  pi.on("session_start", (_event, ctx) => {
    if (ctx.hasUI) coverTreeScreens(ctx.ui);
  });
}

/**
 * Replaces the `render` method of Pi's tree screen class, since Pi
 * has no event for an opened tree screen, and opens a cover on each
 * new screen's first draw. The rows drawn stay Pi's own, so the
 * screen still works when no cover opens.
 */
function coverTreeScreens(ui: ExtensionUIContext): void {
  const covered = new WeakSet<TreeSelectorComponent>();
  TreeSelectorComponent.prototype.render = function (this: TreeSelectorComponent, width: number): readonly string[] {
    const isFirstDraw = !covered.has(this);
    if (isFirstDraw) {
      covered.add(this);
      // Pi is in the middle of a draw here, so the cover opens after it.
      queueMicrotask(() => void showTreeCover(ui, this));
    }
    return Container.prototype.render.call(this, width);
  };
}

/**
 * Shows the cover for one tree screen until the user picks or
 * cancels. A screen not laid out as in Pi 1.10.0 gets no cover.
 */
async function showTreeCover(ui: ExtensionUIContext, screen: TreeSelectorComponent): Promise<void> {
  try {
    const parts = findTreeParts(screen);
    if (parts === null) return;
    await ui.custom<void>((tui, _theme, _keybindings, close) => makeTreeCover(screen, parts, tui, close), {
      overlay: true,
      overlayOptions: { anchor: "top-left", width: "100%", maxHeight: "100%", margin: 0 },
    });
  } catch {
    // Pi's own screen is still drawn and still takes the keys.
  }
}

/** Returns the parts the cover draws, or null when the screen is not laid out as in Pi 1.10.0. */
function findTreeParts(screen: TreeSelectorComponent): TreeParts | null {
  const children = screen.children;
  const keyHelp = children[KEY_HELP_PLACE];
  const searchLine = children[SEARCH_LINE_PLACE];
  const listBox = children[LIST_BOX_PLACE];
  const labelBox = children[LABEL_BOX_PLACE];
  const hasOtherLayout = children.length !== CHILD_COUNT;
  if (hasOtherLayout || !keyHelp || !searchLine || !listBox || !labelBox) return null;
  return { keyHelp, searchLine, listBox, labelBox };
}

/**
 * Builds the cover. It draws the screen's search line and list on
 * every row and hands each key to the screen, so Pi's keys, search,
 * labels and pick work as before.
 */
function makeTreeCover(
  screen: TreeSelectorComponent,
  parts: TreeParts,
  tui: TUI,
  close: () => void,
): Component & Focusable {
  const list = screen.getTreeList();
  const { onSelect, onCancel } = list;
  // Pi closes its own screen in these two callbacks. The cover closes first, so the focus is back on Pi's screen when Pi moves it on.
  list.onSelect = (entryId) => {
    close();
    onSelect?.(entryId);
  };
  list.onCancel = () => {
    close();
    onCancel?.();
  };
  return {
    // Passed on to Pi's screen, so Pi places the cursor in the search line or the label box.
    get focused(): boolean {
      return screen.focused;
    },
    set focused(value: boolean) {
      screen.focused = value;
      // Pi takes the focus away when a dialog replaces its tree screen. The cover then closes after that change of focus, or it would hide the dialog.
      if (!value) queueMicrotask(close);
    },
    render(width: number): string[] {
      const screenRows = tui.terminal.rows;
      const keyHelp = parts.keyHelp.render(width);
      // Set on each draw, since the phone's keyboard changes the row count while the tree is open.
      (list as unknown as SizableTreeList).maxVisibleLines = countTreeRows(screenRows, keyHelp.length);
      const body = [
        ...parts.searchLine.render(width),
        ...parts.listBox.render(width),
        ...parts.labelBox.render(width),
      ];
      return fillTreeScreen(body, keyHelp, screenRows);
    },
    handleInput(data: string): void {
      screen.handleInput(data);
    },
    invalidate(): void {
      screen.invalidate();
    },
  };
}
