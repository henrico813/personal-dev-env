/**
 * The lines of `/board`, the blocks NEEDS YOU, ACTIVE, IN REVIEW and
 * QUEUE, drawn from the last board read with no process started. It
 * imports nothing from Pi at run time, so `node --test` runs its
 * tests. Start with `drawBoardEntry`.
 */
import { type Board, type BoardState, type CardRow, type Cut, type StageCount, type TodoCounts, type Wait, describeNoBoard, describeWait, findUnreadReason, listQueuedKeys, makeVisibleBoard } from "./board.ts";

/** A phone's width, the widest line `/board` and a card's details draw. */
export const PHONE_COLUMNS = 40;

/** The first word of a card's row, for each next step that has a short word. */
const STEP_MARKS = new Map([["wait_worker", "wkr"], ["start_worker", "none"], ["fix_ci", "!"], ["review_pr", "ok"]]);

/**
 * The wait kinds NEEDS YOU folds into one row each, with the row for a
 * count, such as `rev 2 to review (below)`. The hub sends no `proposal`
 * wait yet.
 */
const FOLDED_KINDS = new Map<string, (count: number) => string>([
  ["review", (count) => `rev ${count} to review (below)`],
  ["proposal", (count) => `ref ${count} ${count === 1 ? "proposal" : "proposals"} (/qg)`],
]);

/**
 * The columns a wait row's first word is padded to, such as `apv` or
 * `Q12`. A longer word, such as `card`, pushes the rest of its row one
 * column right.
 */
const MARK_COLUMNS = 3;

/** The indent of each row under a block's heading. */
const ROW_INDENT = "  ";

/** The most rows the QUEUE block lists before it counts the rest. */
const QUEUE_ROWS = 5;

/**
 * Returns the lines `/board` appends to the chat, drawn at 40 columns
 * from the last read, or the one line of `describeNoBoard` before the
 * first good read. After a failed read the first line names it, such
 * as `board not read since 15:06: no vault`, and each problem the hub
 * reports follows as a `!` line.
 */
export function drawBoardEntry(state: BoardState, cut: Cut): string[] {
  const board = makeVisibleBoard(state);
  if (board === null) return [cut(describeNoBoard(state), PHONE_COLUMNS)];
  const failure = state.error === null ? [] : [cut(`board not read since ${board.read_at}: ${state.error}`, PHONE_COLUMNS)];
  const problems = board.problems.map((problem) => cut(`! ${problem}`, PHONE_COLUMNS));
  return [...failure, ...problems, ...drawPipeline(board, PHONE_COLUMNS, cut)];
}

/**
 * Returns the lines of `/board`, the blocks NEEDS YOU, ACTIVE, IN
 * REVIEW and QUEUE one after another, each line cut to `width`. It
 * reads only `board`, so it starts no process.
 */
export function drawPipeline(board: Board, width: number, cut: Cut): string[] {
  const { active, in_review: review } = board;
  const failWord = review.failing === 1 ? "fails" : "fail";
  const fails = review.failing > 0 ? ` · ${review.failing} ${failWord}` : "";
  const blocks = [
    [formatWaitHeading(board), ...listWaitRows(board.waits)],
    [`ACTIVE (${formatStage(active)} · ${active.working} working)`, ...listCardRows(board, "active")],
    [`IN REVIEW (${formatStage(review)}${fails})`, ...listCardRows(board, "in-review")],
    [formatQueueHeading(board.todo, width), ...listQueueRows(board)],
  ];
  const lines = blocks.flatMap(([heading, ...rows]) => [heading, ...rows.map((row) => `${ROW_INDENT}${row}`)]);
  return lines.map((line) => cut(line, width));
}

/**
 * Cuts the stored lines of a `/board` entry again on each redraw, to
 * `width` or 40 columns, whichever is less.
 */
export function cutBoardEntry(lines: string[], width: number, cut: Cut): string[] {
  const columns = Math.min(width, PHONE_COLUMNS);
  return lines.map((line) => cut(line, columns));
}

/**
 * Returns the NEEDS YOU heading, such as `NEEDS YOU (9) /q`. When the
 * waits went unread it says why in place of the count, such as
 * `NEEDS YOU (waits not read: no run folder)`.
 */
function formatWaitHeading(board: Board): string {
  const unread = findUnreadReason(board);
  return unread === null ? `NEEDS YOU (${board.waiting_count}) /q` : `NEEDS YOU (${unread})`;
}

/**
 * Returns the QUEUE heading, such as `QUEUE (14 todo · 12 ready)`. It
 * leaves out the word `todo` when the heading would not fit `width`.
 */
function formatQueueHeading(todo: TodoCounts, width: number): string {
  const queued = todo.queued > 0 ? ` · ${todo.queued} queued` : "";
  const counts = `${todo.ready} ready${queued}`;
  const heading = `QUEUE (${todo.count} todo · ${counts})`;
  return heading.length <= width ? heading : `QUEUE (${todo.count} · ${counts})`;
}

/** Returns one row per wait, such as `tab docs-fix needs the API key`, with each folded kind as one row at its first wait's place. */
function listWaitRows(waits: Wait[]): string[] {
  return waits.flatMap((wait) => {
    const describeFold = FOLDED_KINDS.get(wait.kind);
    if (describeFold === undefined) return [describeWait(wait, MARK_COLUMNS)];
    const sameKind = waits.filter((other) => other.kind === wait.kind);
    return sameKind[0] === wait ? [describeFold(sameKind.length)] : [];
  });
}

/** Returns the rows of one stage's cards in reply order, such as `wkr DEMO-118 tests pass`, their first words padded to one width. */
function listCardRows(board: Board, stage: string): string[] {
  const cards = board.cards.filter((card) => card.stage === stage);
  const marks = cards.map(pickCardMark);
  const markWidth = Math.max(0, ...marks.map((mark) => mark.length));
  return cards.map((card, at) => `${marks[at].padEnd(markWidth)} ${card.key} ${describeCardStep(card)}`);
}

/**
 * Returns a card row's first word, such as `wkr` for a card a live
 * worker holds. A step with no short word gives `you` when it is the
 * user's to do and `-` when not.
 */
function pickCardMark(card: CardRow): string {
  const unknownMark = card.needs_owner ? "you" : "-";
  return STEP_MARKS.get(card.next) ?? unknownMark;
}

/**
 * Returns what a card row says after the key, such as `PR #336 fails`.
 * A step with no short word shows its detail and then the hub's own
 * word, such as `no report for 2h (check_stalled)`.
 */
function describeCardStep(card: CardRow): string {
  const detail = card.next_detail ?? card.work_summary;
  if (STEP_MARKS.has(card.next)) return detail ?? card.next.replaceAll("_", " ");
  return detail === null ? card.next : `${detail} (${card.next})`;
}

/**
 * Returns the QUEUE rows, at most five. The queued cards come first in
 * queue order, such as `q1  DEMO-22 Share a search`, then the ready
 * cards not queued, such as `rdy DEMO-20 Export to CSV`. A last line
 * counts the cards not listed, such as `... (+2 queued, +7 ready, /qt)`.
 */
function listQueueRows(board: Board): string[] {
  const todo = board.cards.filter((card) => card.stage === "todo");
  const queuedKeys = listQueuedKeys(board.todo);
  // The reply lists only the first 20 todo cards, so queued keys past them are missing here.
  // A ready one of those then counts in `+N ready` too.
  const queuedCards = queuedKeys.flatMap((key) => todo.filter((card) => card.key === key));
  const readyCards = todo.filter((card) => card.readiness === "ready").filter((card) => !queuedKeys.includes(card.key));
  const queuedRows = queuedCards.map((card) => {
    const mark = `q${queuedKeys.indexOf(card.key) + 1}`;
    return `${mark.padEnd(MARK_COLUMNS)} ${card.key} ${card.title}`;
  });
  const readyRows = readyCards.map((card) => `rdy ${card.key} ${card.title}`);
  const rows = [...queuedRows, ...readyRows].slice(0, QUEUE_ROWS);
  const listedQueued = Math.min(queuedRows.length, rows.length);
  // Hub counts a queued card that is ready in `ready` too, so it is taken out of the ready count.
  const queuedReady = queuedCards.filter((card) => card.readiness === "ready").length;
  const unlistedReady = board.todo.ready - queuedReady - (rows.length - listedQueued);
  return [...rows, ...drawUnlistedCount(board.todo.queued - listedQueued, unlistedReady)];
}

/** Returns the line that counts the QUEUE cards not listed, such as `... (+2 queued, +7 ready, /qt)`, or none when every card shows. */
function drawUnlistedCount(queued: number, ready: number): string[] {
  const queuedCount = queued > 0 ? [`+${queued} queued`] : [];
  const readyCount = ready > 0 ? [`+${ready} ready`] : [];
  const counts = [...queuedCount, ...readyCount];
  return counts.length === 0 ? [] : [`... (${counts.join(", ")}, /qt)`];
}

/** Returns `5/16`, or `5` when the limit is unknown. */
function formatStage(stage: StageCount): string {
  return stage.limit === null ? String(stage.count) : `${stage.count}/${stage.limit}`;
}
