/**
 * The `/qr` and `/ql` card lists, one stage at a time. It reads the
 * stage's cards with `card list` and each card's newest next step,
 * holds the vim move, and draws a card's detail. It imports nothing
 * from Pi at run time, so `node --test` runs its tests. Start with
 * `readStageCards`.
 */
import { type Cut, type Exec } from "./board.ts";
import { QUEUE_COLUMNS, isRecord, parseReply, readNextStep } from "./queue.ts";

/** A card stage a queue screen lists. */
export type StageName = "active" | "in-review";

/** One card of a stage, with its newest next step. */
export interface StageCard {
  key: string;
  title: string;
  next: string;
}

/** A stage read: the cards in list order, or why none were read. */
export interface StageRead {
  cards: StageCard[];
  error: string | null;
}

/** Each `card` read takes well under a second; this allows for a slow vault. */
const READ_TIMEOUT_MS = 30_000;

/**
 * Reads the cards of `stage`, each with its newest next step, in
 * `card list` order. A failed list read gives no cards and the reason.
 */
export async function readStageCards(exec: Exec, stage: StageName): Promise<StageRead> {
  const listed = parseReply(await exec("card", ["list", "--stage", stage, "--json"], { timeout: READ_TIMEOUT_MS }));
  if (!listed.ok || !Array.isArray(listed.value)) {
    return { cards: [], error: listed.ok ? "no card list" : listed.reason };
  }
  const cards = listed.value.flatMap((card) =>
    isRecord(card) && typeof card.key === "string"
      ? [{ key: card.key, title: typeof card.title === "string" ? card.title : "" }]
      : [],
  );
  const nextSteps = await Promise.all(cards.map((card) => readNextStep(exec, card.key)));
  return {
    cards: cards.map((card, place) => ({ ...card, next: nextSteps[place] ?? "no next step" })),
    error: null,
  };
}

/**
 * Moves a selection by one vim key: `j` down, `k` up, `g` first,
 * `G` last. The result stays inside the list, and any other key
 * leaves the selection where it is.
 */
export function moveStageSelection(index: number, key: string, length: number): number {
  if (length <= 0) return 0;
  const at = Math.min(Math.max(index, 0), length - 1);
  const moved = key === "j" ? at + 1 : key === "k" ? at - 1 : key === "g" ? 0 : key === "G" ? length - 1 : at;
  return Math.min(Math.max(moved, 0), length - 1);
}

/**
 * Returns a card's detail lines, each cut to `width` or 40 columns,
 * whichever is less, so none wraps on a phone.
 */
export function drawStageDetail(card: StageCard, stage: StageName, width: number, cut: Cut): string[] {
  const columns = Math.min(width, QUEUE_COLUMNS);
  return [`${card.key} ${card.title}`, `stage: ${stage}`, `next: ${card.next}`].map((line) => cut(line, columns));
}
