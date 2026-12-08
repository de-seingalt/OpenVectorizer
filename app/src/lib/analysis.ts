// Maps of the raster analysis (docs/UI.md, step 1): which exist, and how their bytes become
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

/** Layers of the Analysis tab, in the order of the pipeline; `original` needs no engine. */
export type LayerChoice = LayerKind | 'original';
export const LAYERS: readonly LayerChoice[] = [
  'original',
  'cleaned',
  'removed',
  'noise',
  'blocks',
  'busy',
  'thresholds',
  'edges',
  'blur',
  'status',
  'ridges',
];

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

/** Colors of the classes 1, 2… of the class layers. */
export const CLASS_COLORS: Partial<Record<LayerKind, readonly string[]>> = {
  status: ['#16a34a', '#f97316'],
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
