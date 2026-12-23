/**
 * The /qq answer list. The user picks a waiting question from a list of
 * card keys and titles, picks a choice or types an answer, and confirms
 * before it saves. Start with `openAnswerList`.
 */
import { type ExtensionCommandContext, getSelectListTheme } from "@earendil-works/pi-coding-agent";
import { Container, decodeKittyPrintable, SelectList, Text } from "@earendil-works/pi-tui";
import type { AnswerActions } from "./answer-screen.ts";
import type { PickedAnswer } from "./answers.ts";
import { type BoardState, describeNoQuestions, listVisibleQuestions, type Question } from "./board.ts";
import { paint } from "./colors.ts";

/** Rows of the question list, so the picked row stays on a phone screen. */
const LIST_ROWS = 5;

/** The last option of the choice list, which opens a text box. */
const TYPE_OWN = "Type an answer";

/** Sent to the list as the Down and Up arrow codes, so j and k wrap at the ends as the arrows do. */
const ARROW_FOR_KEY = new Map([
  ["j", "\x1b[B"],
  ["k", "\x1b[A"],
]);

/** Lists the waiting questions and saves the answer to the one picked. */
export async function openAnswerList(
  ctx: ExtensionCommandContext,
  state: BoardState,
  actions: AnswerActions,
): Promise<void> {
  const notice = describeNoQuestions(state);
  if (notice !== null) {
    ctx.ui.notify(notice, "info");
    return;
  }
  const question = await pickQuestion(ctx, listVisibleQuestions(state), actions);
  if (question === null) return;
  const pick = await pickAnswer(ctx, question);
  if (pick === null) return;
  const answer = pick.kind === "choice" ? `${pick.choice.label}: ${pick.choice.text}` : pick.text;
  // Text meant for the chat can land in the answer box, so show it first.
  if (!(await ctx.ui.confirm(`Save for ${question.key}?`, `${question.title}\n${answer}`))) return;
  const outcome = await actions.saveAndTellHub(question, pick);
  if (outcome.kind === "kept") ctx.ui.notify(`not saved: ${outcome.reason}`, "error");
  if (outcome.kind === "saved-with-note") ctx.ui.notify(outcome.note, "warning");
}

/** Shows the questions as card key and title, a few rows at a time. `?` closes it and prints the help. */
function pickQuestion(ctx: ExtensionCommandContext, questions: Question[], actions: AnswerActions): Promise<Question | null> {
  const items = questions.map((question, place) => ({
    value: String(place),
    label: `${question.key} ${question.title}`,
  }));
  return ctx.ui.custom<Question | null>((tui, theme, _keybindings, done) => {
    const container = new Container();
    container.addChild(new Text(theme.fg("accent", `Waiting questions (${questions.length})`)));
    const list = new SelectList(items, Math.min(items.length, LIST_ROWS), getSelectListTheme());
    list.onSelect = (item) => done(questions[Number(item.value)] ?? null);
    list.onCancel = () => done(null);
    container.addChild(list);
    container.addChild(new Text(paint("quiet", "j/k pick  Enter answer  ?  Esc")));
    return {
      render: (width: number) => container.render(width),
      invalidate: () => container.invalidate(),
      handleInput(data: string): void {
        const key = decodeKittyPrintable(data) ?? data;
        // The list would hide help printed into the chat, so `?` closes it first.
        if (key === "?") {
          done(null);
          actions.showHelp("qq");
        } else list.handleInput(ARROW_FOR_KEY.get(key) ?? data);
        tui.requestRender();
      },
    };
  });
}

/** Asks for one of the question's choices, or a typed answer. */
async function pickAnswer(ctx: ExtensionCommandContext, question: Question): Promise<PickedAnswer | null> {
  const title = `${question.key}: ${question.title}`;
  const options = question.choices.map((choice) => `${choice.label}. ${choice.text}`);
  const picked = options.length === 0 ? TYPE_OWN : await ctx.ui.select(title, [...options, TYPE_OWN]);
  if (picked === undefined) return null;
  const choice = question.choices[options.indexOf(picked)];
  if (choice !== undefined) return { kind: "choice", choice };
  const text = (await ctx.ui.input(title, "Your answer"))?.trim() ?? "";
  return text === "" ? null : { kind: "typed", text };
}
