// Colour picker maths: a picked pixel as HEX / RGB / HSL / OKLCH text, and the WCAG
// contrast ratio between two picks. Pure, so color.test.ts covers it.

export type RGB = [number, number, number];
export const FORMATS = ["hex", "rgb", "hsl", "oklch"] as const;
export type Format = (typeof FORMATS)[number];

const round = (v: number, places = 0) => Math.round(v * 10 ** places) / 10 ** places;

export function hex([r, g, b]: RGB) {
  return "#" + [r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("").toUpperCase();
}

function hsl([r, g, b]: RGB): RGB {
  const [R, G, B] = [r / 255, g / 255, b / 255];
  const max = Math.max(R, G, B);
  const min = Math.min(R, G, B);
  const l = (max + min) / 2;
  const d = max - min;
  if (!d) return [0, 0, round(l * 100)];
  const s = d / (1 - Math.abs(2 * l - 1));
  const h = max === R ? ((G - B) / d) % 6 : max === G ? (B - R) / d + 2 : (R - G) / d + 4;
  return [round((h * 60 + 360) % 360), round(s * 100), round(l * 100)];
}

const linear = (c: number) => {
  const v = c / 255;
  return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
};

/** OKLCH (Björn Ottosson's OKLab, polar): lightness 0-1, chroma, hue in degrees. */
function oklch([r, g, b]: RGB): RGB {
  const [R, G, B] = [linear(r), linear(g), linear(b)];
  const l = Math.cbrt(0.4122214708 * R + 0.5363325363 * G + 0.0514459929 * B);
  const m = Math.cbrt(0.2119034982 * R + 0.6806995451 * G + 0.1073969566 * B);
  const s = Math.cbrt(0.0883024619 * R + 0.2817188376 * G + 0.6299787005 * B);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  const C = Math.hypot(a, bb);
  const H = C < 1e-4 ? 0 : (Math.atan2(bb, a) * 180) / Math.PI;
  return [L, C, (H + 360) % 360];
}

export function format(c: RGB, f: Format): string {
  switch (f) {
    case "hex":
      return hex(c);
    case "rgb":
      return `rgb(${c[0]}, ${c[1]}, ${c[2]})`;
    case "hsl": {
      const [h, s, l] = hsl(c);
      return `hsl(${h}, ${s}%, ${l}%)`;
    }
    case "oklch": {
      const [l, ch, h] = oklch(c);
      return `oklch(${round(l * 100, 1)}% ${round(ch, 3)} ${round(h, 1)})`;
    }
  }
}

/** WCAG 2 relative luminance. */
function luminance([r, g, b]: RGB) {
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

/** WCAG contrast ratio, 1 to 21. */
export function contrast(a: RGB, b: RGB) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/** Grade for normal-size text: AAA ≥ 7, AA ≥ 4.5, "AA large" ≥ 3 (big or bold text only). */
export function grade(ratio: number) {
  return ratio >= 7 ? "AAA" : ratio >= 4.5 ? "AA" : ratio >= 3 ? "AA large" : "Fail";
}
