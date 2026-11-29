import { test } from "node:test";
import assert from "node:assert/strict";
import { contrast, format, grade, type RGB } from "./color.ts";

const blue: RGB = [30, 64, 175];

test("formats: hex, rgb, hsl, oklch", () => {
  assert.equal(format(blue, "hex"), "#1E40AF");
  assert.equal(format(blue, "rgb"), "rgb(30, 64, 175)");
  assert.equal(format(blue, "hsl"), "hsl(226, 71%, 40%)");
  // Reference value for pure red: oklch(62.8% 0.2577 29.23) (Ottosson / CSS Color 4).
  assert.equal(format([255, 0, 0], "oklch"), "oklch(62.8% 0.258 29.2)");
  assert.equal(format([255, 255, 255], "oklch"), "oklch(100% 0 0)");
  assert.equal(format([128, 128, 128], "hsl"), "hsl(0, 0%, 50%)");
  assert.equal(format([255, 0, 0], "hsl"), "hsl(0, 100%, 50%)");
});

test("contrast: WCAG ratios and grades", () => {
  assert.equal(contrast([0, 0, 0], [255, 255, 255]).toFixed(1), "21.0");
  assert.equal(contrast([255, 255, 255], [0, 0, 0]).toFixed(1), "21.0"); // order doesn't matter
  assert.equal(contrast([119, 119, 119], [255, 255, 255]).toFixed(2), "4.48"); // the famous #777
  assert.equal(grade(21), "AAA");
  assert.equal(grade(4.48), "AA large");
  assert.equal(grade(4.5), "AA");
  assert.equal(grade(2), "Fail");
});
