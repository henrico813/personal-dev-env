import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { paint, setPaintProfile } from "./colors.ts";

describe("paint", () => {
  test("paint uses everforest hex for waits", () => {
    setPaintProfile("everforest-dark");
    try {
      assert.equal(paint("waits", "3"), "\x1b[38;2;214;153;182m3\x1b[39m");
    } finally {
      setPaintProfile(null);
    }
  });

  test("paint uses everforest hex for problem", () => {
    setPaintProfile("everforest-dark");
    try {
      assert.equal(paint("problem", "!"), "\x1b[38;2;230;126;128m!\x1b[39m");
    } finally {
      setPaintProfile(null);
    }
  });

  test("paint uses everforest subtle for quiet", () => {
    setPaintProfile("everforest-dark");
    try {
      assert.equal(paint("quiet", "read"), "\x1b[38;2;133;146;137mread\x1b[39m");
    } finally {
      setPaintProfile(null);
    }
  });

  test("paint falls back to ANSI without profile", () => {
    setPaintProfile(null);
    assert.equal(paint("waits", "3"), "\x1b[35m3\x1b[39m");
    assert.equal(paint("quiet", "read"), "\x1b[2mread\x1b[22m");
  });

  test("paint returns plain text with NO_COLOR", () => {
    setPaintProfile("everforest-dark");
    const saved = process.env.NO_COLOR;
    process.env.NO_COLOR = "1";
    try {
      assert.equal(paint("waits", "3"), "3");
    } finally {
      if (saved === undefined) delete process.env.NO_COLOR;
      else process.env.NO_COLOR = saved;
      setPaintProfile(null);
    }
  });
});
