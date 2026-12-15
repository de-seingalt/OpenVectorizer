// The Detail slider (docs/ALGORITHM.md §20): the settings it drives, for the values shown as
// "automatic" in the panels. Mirrors `Driven::at` and the constants of crates/core/src/options.rs
// (checked by slider.test.ts).
import type { Options } from './generated/Options';

/** The settings that the slider drives at one position (`Driven` in options.rs). */
export type Driven = {
  minAreaPx: number;
  denoise: number;
  scale: number;
  smoothness: number;
  geometry: number;
};

/** Position, then (merge, minimum area, k0, tolerance) and (clean-up, scale, smoothness). */
export const SLIDER: readonly (readonly [
  number,
  readonly [number, number, number, number],
  readonly [number, number, number],
])[] = [
  [0.0, [-1.0, 48.0, 0.0, 0.2], [1.0, 0.75, 0.25]],
  [0.1, [-0.5, 32.0, 0.0, 0.2], [1.0, 0.75, 0.25]],
  [0.2, [0.0, 24.0, 0.0, 0.2], [1.0, 0.75, 0.25]],
  [0.3, [0.4, 16.0, 0.2, 0.2], [1.0, 0.75, 0.25]],
  [0.4, [0.8, 12.0, 0.2, 0.4], [1.0, 0.75, 0.25]],
  [0.5, [1.25, 6.0, 0.2, 0.4], [1.0, 0.5, 0.25]],
  [0.6, [1.25, 4.5, 0.2, 0.4], [0.7, 0.3, 0.25]],
  [0.7, [1.25, 3.0, 0.4, 0.6], [0.7, 0.3, 0.25]],
  [0.8, [1.25, 2.0, 0.4, 1.0], [0.7, 0.15, 0.1]],
  [1.0, [1.25, 1.0, 1.0, 1.25], [0.5, 0.15, 0.1]],
];
/** Geometry at every anchor. */
export const GEOMETRY = 0.25;
export const DEFAULT_DETAIL = 0.6;
/** HQ off: above this many pixels analyzed, Detail stops at `BUDGET_DETAIL`. */
export const BUDGET_PIXELS = 1 << 20;
export const BUDGET_DETAIL = 0.8;
/** The engine's cap on the pixels analyzed. */
export const PIXEL_CAP = 4 << 20;
/** The smallest cap: no reduction below 256 × 256 pixels. */
export const MIN_PIXEL_CAP = 1 << 16;
/** Pixel art: automatic Rounding at Detail 0 (0 from the default up). */
export const ROUNDING_AT_ZERO = 0.5;
/** Pixel art without a grid: default and range of the cap on the cells of the longest side. */
export const DEFAULT_MAX_CELLS = 256;
export const MAX_CELLS_RANGE = [16, 1024] as const;

const anchor = (i: number): Driven => {
  const [, [, minAreaPx], [denoise, scale, smoothness]] = SLIDER[i]!;
  return { minAreaPx, denoise, scale, smoothness, geometry: GEOMETRY };
};

/** The settings at `detail`: linear between the anchors, geometric for the minimum area. */
export function driven(detail: number): Driven {
  const d = Math.min(1, Math.max(0, detail));
  let i = 0;
  for (let k = 0; k < SLIDER.length; k++) if (SLIDER[k]![0] <= d) i = k;
  i = Math.min(i, SLIDER.length - 2);
  const a = anchor(i);
  const b = anchor(i + 1);
  const t = (d - SLIDER[i]![0]) / (SLIDER[i + 1]![0] - SLIDER[i]![0]);
  if (t <= 0) return a;
  if (t >= 1) return b;
  const lerp = (x: number, y: number) => x + (y - x) * t;
  return {
    minAreaPx: Math.exp(lerp(Math.log(a.minAreaPx), Math.log(b.minAreaPx))),
    denoise: lerp(a.denoise, b.denoise),
    scale: lerp(a.scale, b.scale),
    smoothness: lerp(a.smoothness, b.smoothness),
    geometry: lerp(a.geometry, b.geometry),
  };
}

/**
 * The Preparation clean-up (mirrors crates/core/src/raster/cleanup.rs): its strength on a
 * compressed or grainy image at the default Detail, and the factor Detail applies to it — one
 * value per band with High quality off (light below 1/3, middle, detailed from 2/3), continuous
 * through the band values with it on.
 */
export const CLEANED_STRENGTH = 0.7;
export const CLEAN_BANDS = [1 / 3, 2 / 3] as const;
export const CLEAN_BAND_POSITIONS = [1 / 6, DEFAULT_DETAIL, 5 / 6] as const;
export const CLEAN_BAND_FACTORS = [1 / 0.7, 1, 0.5 / 0.7] as const;

/** The band of the slider `detail` falls in (0: light, 1: middle, 2: detailed). */
export const cleanBand = (detail: number) => CLEAN_BANDS.filter((b) => detail >= b).length;

/** The factor of Detail on the clean-up's strength (mirrors `detail_factor`). */
export function cleanFactor(detail: number, hq: boolean): number {
  const f = CLEAN_BAND_FACTORS;
  if (!hq) return f[cleanBand(detail)]!;
  const d = Math.min(1, Math.max(0, detail));
  const p = CLEAN_BAND_POSITIONS;
  if (d <= p[0]) return f[0];
  for (let k = 0; k < 2; k++) {
    if (d <= p[k + 1]!) return f[k]! + (f[k + 1]! - f[k]!) * ((d - p[k]!) / (p[k + 1]! - p[k]!));
  }
  return f[2];
}

/** Pixel art: Rounding on automatic. */
export const autoRounding = (detail: number) => ROUNDING_AT_ZERO * Math.max(0, 1 - detail / DEFAULT_DETAIL);

/**
 * The pixels the engine analyzes for an image of `pixels` pixels (mirrors `Options::pixel_cap_for`):
 * the cap, or the voluntary reduction `sizeRatio` (at least `MIN_PIXEL_CAP`, under `maxPixels`).
 */
export function analyzedPixels(o: Pick<Options, 'maxPixels' | 'sizeRatio'>, pixels: number): number {
  if (o.sizeRatio === null) return Math.min(pixels, o.maxPixels || PIXEL_CAP);
  const cap = Math.max(Math.ceil(pixels * o.sizeRatio * o.sizeRatio), MIN_PIXEL_CAP);
  return Math.min(pixels, o.maxPixels ? Math.min(cap, o.maxPixels) : cap);
}

/** Detail as the engine applies it to an image of `pixels` pixels (the budget of HQ off). */
export function budgetedDetail(o: Pick<Options, 'detail' | 'hq' | 'maxPixels' | 'sizeRatio'>, pixels: number): number {
  const analyzed = analyzedPixels(o, pixels);
  return !o.hq && analyzed > BUDGET_PIXELS ? Math.min(o.detail, BUDGET_DETAIL) : o.detail;
}

/** The settings that the slider drives, as the engine resolves them: set by hand, or automatic. */
export function resolved(o: Options): Driven & { rounding: number } {
  const d = driven(o.detail);
  return {
    minAreaPx: o.minAreaPx ?? d.minAreaPx,
    denoise: o.denoise ?? d.denoise,
    scale: o.scale ?? d.scale,
    smoothness: o.smoothness ?? d.smoothness,
    geometry: o.geometry ?? d.geometry,
    rounding: o.rounding ?? autoRounding(o.detail),
  };
}
