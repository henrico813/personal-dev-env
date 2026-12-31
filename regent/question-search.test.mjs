import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { matchesSearch } from "./question-search.ts";

describe("matchesSearch", () => {
  const fields = ["PDEV-1288", "Deploy the hub fix?", "Deploy it now or wait."];

  test("requires every word, ignoring case", () => {
    assert.equal(matchesSearch(fields, "deploy FIX"), true);
    assert.equal(matchesSearch(fields, "deploy laptop"), false);
  });

  test("matches everything for an empty query", () => {
    assert.equal(matchesSearch(fields, ""), true);
  });
});
