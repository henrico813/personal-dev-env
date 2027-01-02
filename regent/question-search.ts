/**
 * The search of the /q list. It imports nothing from Pi, so
 * `node --test` runs its tests.
 */

/** The text a search looks in, such as a card key or session name, a title and a question's text. */
export type SearchFields = readonly string[];

/**
 * Says whether every word of `query` is in one of `fields`, ignoring
 * case. An empty query matches all, so `deploy fix` matches
 * `PDEV-1 Deploy the hub fix?` and `""` matches anything.
 */
export function matchesSearch(fields: SearchFields, query: string): boolean {
  const haystack = fields.join("\n").toLowerCase();
  return query.toLowerCase().split(/\s+/).filter(Boolean).every((word) => haystack.includes(word));
}

/** What the search line holds, and whether keys type into it. */
export interface SearchState {
  query: string;
  /** True from `/` until Enter or Esc. */
  typing: boolean;
}

/** Returns a search that holds nothing. */
export function makeSearch(): SearchState {
  return { query: "", typing: false };
}

/**
 * Applies one key to a search that is typing: a printable key adds to
 * the query, Backspace takes off its last character, Enter stops typing
 * and keeps the query, and Esc clears it.
 */
export function typeIntoSearch(search: SearchState, key: "enter" | "escape" | "backspace" | string): void {
  if (key === "enter") search.typing = false;
  else if (key === "escape") Object.assign(search, makeSearch());
  else if (key === "backspace") search.query = search.query.slice(0, -1);
  else search.query += key;
}

/** Returns the search line, such as `/ deploy_` while typing, or null when there is no search. */
export function drawSearchLine(search: SearchState): string | null {
  if (!search.typing && search.query === "") return null;
  return `/ ${search.query}${search.typing ? "_" : ""}`;
}
