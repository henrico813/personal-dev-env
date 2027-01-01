// Adds the /artifacts route and command to OpenCode, and the review count
// above a session's prompt and in the home footer. The screen's state and
// rows come from regent's artifact-panel.ts. OpenCode compiles this JSX
// itself, and tui.js calls addArtifactScreen once at startup.
import { useKeyboard, useTerminalDimensions } from "@opentui/solid";
import { createSignal, For, onCleanup, Show } from "solid-js";

/** How long the count waits after a list read ends before it reads again. */
const COUNT_GAP_MS = 30_000;

/** One count read in this many reads every card again, so a plan a card links later is counted. */
const FRESH_READ_EVERY = 10;

/**
 * Adds the /artifacts route and command and the footer count. `regent` holds
 * the modules tui.js loaded from the installed regent, and `service` is the
 * one artifact service kept for OpenCode's life.
 */
export function addArtifactScreen(api, { regent, service, findRun }) {
  const [count, setCount] = createSignal(null);
  service.count.redraw = () => setCount(service.count.shown);
  let back;
  const goBack = () => api.ui.router.navigate(back ?? { type: "home" });

  api.ui.router.register({
    name: "artifacts",
    render: ({ data }) => <ArtifactRoute api={api} regent={regent} deps={data.deps} close={goBack} />,
  });

  api.keymap.layer(() => ({
    mode: "global",
    commands: [
      {
        id: "pde.artifacts.open",
        title: "Artifacts to review",
        group: "PDE",
        palette: true,
        slash: { name: "artifacts" },
        run: async () => {
          const run = await findRun();
          if (run === null) {
            api.ui.toast.show({ message: "not a hub: run hub next here first", variant: "info" });
            return;
          }
          const current = api.ui.router.current();
          // A copy, since the router changes the object it returned when it
          // navigates. A second /artifacts on the screen keeps the first way back.
          if (current?.type !== "plugin" || current.name !== "artifacts") back = current && { ...current };
          const deps = await regent.makeScreenDeps(service, run);
          api.ui.router.navigate({ type: "plugin", name: "artifacts", data: { deps } });
        },
      },
    ],
  }));

  // A session shows the count on a line above the prompt. The home screen
  // hides its footer row on a narrow screen but still paints slot text over
  // the prompt's border, so home shows the count only on a wide screen.
  const countText = () => (count() === null ? null : <text fg={paint(api.theme, "warning")}>{`${count()} art`}</text>);
  api.ui.slot({ append: "home.footer.status", render: () => <HomeCount show={countText} /> });
  api.ui.slot({
    append: "session.composer.top",
    render: () => (count() === null ? null : <box paddingLeft={2}>{countText()}</box>),
  });

  // A throw is dropped, so it never reaches OpenCode, and the next read still runs.
  let reads = 0;
  const refresh = async () => {
    reads += 1;
    await regent.refreshReviewCount(service, await findRun(), reads % FRESH_READ_EVERY === 0);
  };
  const loop = () =>
    void refresh()
      .catch(() => {})
      .finally(() => setTimeout(loop, COUNT_GAP_MS).unref?.());
  loop();
}

/** The fewest columns at which OpenCode's home screen shows its footer row. */
const HOME_FOOTER_COLUMNS = 60;

/** The home footer's count, drawn only when the footer row shows. */
function HomeCount(props) {
  const size = useTerminalDimensions();
  return <Show when={size().width >= HOME_FOOTER_COLUMNS}>{props.show()}</Show>;
}

/** The full-screen route. It takes every key but ctrl and meta chords, and Escape on the list goes back. */
function ArtifactRoute(props) {
  const size = useTerminalDimensions();
  // Bumped on each change, so the rows below draw again.
  const [version, setVersion] = createSignal(0);
  const measure = () => ({ columns: size().width, rows: size().height });
  const panel = new props.regent.ArtifactPanel(
    props.deps,
    () => setVersion((at) => at + 1),
    () => props.close(),
  );
  panel.startList(false);
  onCleanup(() => {
    panel.closed = true;
  });
  useKeyboard((event) => {
    const key = props.regent.readKeyEvent(event);
    if (key === null) return;
    event.preventDefault?.();
    panel.press(key, measure());
  });
  // Drawn again after each change and when the terminal's size changes.
  const shown = () => {
    version();
    return panel.draw(measure());
  };
  return (
    <box flexDirection="column" width="100%" height="100%">
      <For each={shown()}>
        {(line) => (
          <text wrapMode="none">
            <For each={line}>{(part) => <span style={{ fg: paint(props.api.theme, part.color), bold: part.bold === true }}>{part.text}</span>}</For>
          </text>
        )}
      </For>
    </box>
  );
}

/** Maps a panel color to OpenCode's theme, read at draw time so a theme change applies. */
function paint(theme, color) {
  const text = theme.text;
  const feedback = text.feedback;
  if (color === "success") return feedback.success.base;
  if (color === "error") return feedback.error.base;
  if (color === "warning") return feedback.warning.base;
  if (color === "accent") return text.action?.base ?? text.base;
  if (color === "border") return theme.border?.base ?? text.muted;
  if (color === "muted" || color === "dim") return text.muted;
  return text.base;
}
