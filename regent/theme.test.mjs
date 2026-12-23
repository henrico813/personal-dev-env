import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { parseSavedColorProfile, registerColorTheme } from "./theme.ts";

/** Writes PDE config with `config` under a fresh home, and returns the home. */
function makeHome(config) {
  const home = mkdtempSync(join(tmpdir(), "regent-theme-"));
  mkdirSync(join(home, ".config", "pde"), { recursive: true });
  writeFileSync(join(home, ".config", "pde", "config.json"), config);
  return home;
}

/** Registers the theme picker on a stand-in Pi, runs `session_start`, and returns each theme set. */
function runSessionStart(home) {
  const handlers = new Map();
  registerColorTheme({ on: (name, handler) => handlers.set(name, handler) }, home);
  const themes = [];
  handlers.get("session_start")({}, { hasUI: true, ui: { setTheme: (name) => themes.push(name) } });
  return themes;
}

describe("parseSavedColorProfile", () => {
  test("parseSavedColorProfile returns saved profile", () => {
    assert.equal(parseSavedColorProfile('{"color_profile":"everforest-dark"}'), "everforest-dark");
  });

  test("parseSavedColorProfile rejects unknown profile", () => {
    assert.equal(parseSavedColorProfile('{"color_profile":"nord"}'), null);
  });

  test("parseSavedColorProfile rejects broken config", () => {
    assert.equal(parseSavedColorProfile('{"profile":'), null);
    assert.equal(parseSavedColorProfile('{"profile":"full"}'), null);
  });
});

describe("registerColorTheme", () => {
  test("registerColorTheme sets saved profile theme", () => {
    assert.deepEqual(runSessionStart(makeHome('{"color_profile":"gruvbox-dark"}')), ["gruvbox-dark"]);
  });

  test("registerColorTheme keeps Pi theme without profile", () => {
    assert.deepEqual(runSessionStart(makeHome('{"profile":"full"}')), []);
  });
});
