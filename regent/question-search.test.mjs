import assert from "node:assert/strict";
import { test } from "node:test";
import { matchesSearch } from "./question-search.ts";

test("matchesSearch needs every word, in any case", () => {
  const fields = ["PDEV-1288", "Deploy the hub fix?", "Deploy it now or wait."];

  assert.equal(matchesSearch(fields, "deploy FIX"), true);
  assert.equal(matchesSearch(fields, "deploy laptop"), false);
  assert.equal(matchesSearch(fields, ""), true);
});
