// Maps of the raster analysis (docs/UI.md §3.1, pre-processing): how their bytes become
// colors and legends. Pure helpers; the engine computes the bytes (`Engine.layer`).
import type { LayerInfo, LayerKind } from '$lib/engine';

/** A map drawn over the image by the viewer. */
export type Overlay = {
  kind: LayerKind;
  image: ImageData;
  /** Share of the image the pixels cover (see `coverage`). */
  cover: [number, number];
  /** Whether a pixel stands for a tile of several image pixels (drawn as crisp squares). */
  tiles: boolean;
  label: string;
};

/** Sequential scale (dark violet → yellow, after viridis): readable on light and dark images. */
const HEAT_STOPS: readonly [number, number, number][] = [
  [68, 1, 84],
  [59, 82, 139],
  [33, 145, 140],
  [94, 201, 98],
  [253, 231, 37],
];

/** Color of the position `t` (0..1) of the heat scale. */
export function heatColor(t: number): [number, number, number] {
  const x = Math.min(1, Math.max(0, t)) * (HEAT_STOPS.length - 1);
  const i = Math.min(HEAT_STOPS.length - 2, Math.floor(x));
  const f = x - i;
  const [a, b] = [HEAT_STOPS[i]!, HEAT_STOPS[i + 1]!];
  return [0, 1, 2].map((k) => Math.round(a[k]! + (b[k]! - a[k]!) * f)) as [number, number, number];
}

/** CSS gradient of the heat scale, for legends. */
export const HEAT_GRADIENT = `linear-gradient(to right, ${HEAT_STOPS.map((c) => `rgb(${c.join(' ')})`).join(', ')})`;

/**
 * Edge sharpness (σ_b, px) drawn on the edges: the heat scale, from its bright end (sharp) to a
 * mid blue (blurred). Its darkest violet is left out, and the edges get a dark casing, so that both
 * ends read on light and dark images. Perceptually ordered and colorblind-safe (viridis).
 */
export const SHARPNESS_RANGE: readonly [number, number] = [0, 2];
const SHARPNESS_T: readonly [number, number] = [1, 0.3];
/** Color of an edge of blur `blur` px. */
export function sharpnessColor(blur: number): string {
  const f = Math.min(1, Math.max(0, (blur - SHARPNESS_RANGE[0]) / (SHARPNESS_RANGE[1] - SHARPNESS_RANGE[0])));
  const c = heatColor(SHARPNESS_T[0] + (SHARPNESS_T[1] - SHARPNESS_T[0]) * f);
  return `rgb(${c.join(' ')})`;
}
/** CSS gradient of the sharpness scale, sharp on the left. */
export const SHARPNESS_GRADIENT = `linear-gradient(to right, ${[0, 0.25, 0.5, 0.75, 1]
  .map((f) => sharpnessColor(SHARPNESS_RANGE[0] + f * (SHARPNESS_RANGE[1] - SHARPNESS_RANGE[0])))
  .join(', ')})`;
/** Colors of the edges not kept (under the minimum relevance) and of those whose blur was not measured. */
export const NOT_KEPT_COLOR = '#6b7280';
export const UNMEASURED_COLOR = '#f8fafc';

/** Colors of the classes 1, 2… of the class layers. */
export const CLASS_COLORS: Partial<Record<LayerKind, readonly string[]>> = {
  status: ['#16a34a', '#f97316', '#0ea5e9', '#a1a1aa'],
  ridges: ['#a855f7', '#eab308'],
};

function hexColor(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

/** The value of a heat byte (1..255; 0 has none). */
export function heatValue(info: LayerInfo, byte: number): number {
  const t = (byte - 1) / 254;
  if (info.log && info.min > 0 && info.max > 0) return info.min * Math.pow(info.max / info.min, t);
  return info.min + (info.max - info.min) * t;
}

/** The pixels of a layer: one per cell of its grid (scaled to the image by the viewer). */
export function render(info: LayerInfo, data: Uint8Array): ImageData {
  const { width, height } = info;
  const out = new ImageData(Math.max(1, width), Math.max(1, height));
  const px = out.data;
  if (width === 0 || height === 0) return out;
  if (info.encoding === 'rgba') {
    px.set(data.subarray(0, px.length));
    return out;
  }
  const lut = new Uint8ClampedArray(256 * 4);
  if (info.encoding === 'heat') {
    for (let b = 1; b < 256; b++) lut.set([...heatColor((b - 1) / 254), 255], b * 4);
  } else {
    (CLASS_COLORS[info.kind] ?? []).forEach((c, i) => lut.set([...hexColor(c), 255], (i + 1) * 4));
  }
  // One 32-bit word per pixel: the table and the pixels share the platform's byte order.
  const words = new Uint32Array(lut.buffer);
  const out32 = new Uint32Array(px.buffer, px.byteOffset, width * height);
  for (let i = 0; i < out32.length; i++) out32[i] = words[data[i] ?? 0] ?? 0;
  return out;
}

/** Share of the image (horizontally, vertically) the grid of a layer covers (its last cells may overhang). */
export function coverage(info: LayerInfo): [number, number] {
  return [(info.width * info.cell) / info.imageWidth, (info.height * info.cell) / info.imageHeight];
}
