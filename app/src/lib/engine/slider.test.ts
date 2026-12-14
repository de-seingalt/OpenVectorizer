import { describe, expect, it } from 'vitest';
import {
  BUDGET_PIXELS,
  DEFAULT_MAX_CELLS,
  MIN_PIXEL_CAP,
  PIXEL_CAP,
  ROUNDING_AT_ZERO,
  SLIDER,
  analyzedPixels,
  autoRounding,
  driven,
} from './slider';
// The engine's own source: the table here must mirror it.
import rust from '../../../../crates/core/src/options.rs?raw';

const constant = (name: string) => rust.match(new RegExp(`const ${name}: \\w+ = ([^;]+);`))?.[1];

describe('the Detail slider', () => {
  it('mirrors the anchor table and constants of options.rs', () => {
    const rows = [...rust.matchAll(/anchor\(([\d.]+), \[([^\]]+)\], \[([^\]]+)\]\)/g)].map((m) => [
      Number(m[1]),
      m[2]!.split(',').map(Number),
      m[3]!.split(',').map(Number),
    ]);
    expect(rows).toEqual(SLIDER.map(([p, a, b]) => [p, [...a], [...b]]));
    expect(constant('PIXEL_CAP')).toBe('4 << 20');
    expect(PIXEL_CAP).toBe(4 << 20);
    expect(constant('BUDGET_PIXELS')).toBe('1 << 20');
    expect(BUDGET_PIXELS).toBe(1 << 20);
    expect(Number(constant('ROUNDING_AT_ZERO'))).toBe(ROUNDING_AT_ZERO);
    expect(Number(constant('DEFAULT_MAX_CELLS'))).toBe(DEFAULT_MAX_CELLS);
    expect(constant('MIN_PIXEL_CAP')).toBe('1 << 16');
    expect(MIN_PIXEL_CAP).toBe(1 << 16);
  });

  it('analyzes the pixels of the cap or of the size ratio, as the engine', () => {
    // The cases of the engine's test `a_size_ratio_reduces_the_image_and_keeps_the_svg_size`.
    const at = (sizeRatio: number | null, maxPixels: number, pixels: number) =>
      analyzedPixels({ sizeRatio, maxPixels }, pixels);
    expect(at(0.5, 0, 800_000)).toBe(200_000);
    expect(at(0.75, 0, 800_000)).toBe(450_000);
    expect(at(1, 0, 12_000_000)).toBe(12_000_000);
    expect(at(1, 1 << 20, 12_000_000)).toBe(1 << 20);
    expect(at(0.25, 0, 240_000)).toBe(MIN_PIXEL_CAP);
    expect(at(null, 0, 12_000_000)).toBe(PIXEL_CAP);
    expect(at(null, 0, 1000)).toBe(1000);
  });

  it('is exact at the anchors and monotone between them', () => {
    expect(driven(0.6)).toEqual({ minAreaPx: 4.5, denoise: 0.7, scale: 0.3, smoothness: 0.25, geometry: 0.25 });
    let last = driven(0);
    for (let i = 1; i <= 100; i++) {
      const d = driven(i / 100);
      expect(d.minAreaPx).toBeLessThanOrEqual(last.minAreaPx);
      expect(d.denoise).toBeLessThanOrEqual(last.denoise);
      last = d;
    }
    expect(driven(0.9).minAreaPx).toBeCloseTo(Math.SQRT2, 6);
  });

  it('rounds pixel art only below the default', () => {
    expect(autoRounding(0)).toBe(ROUNDING_AT_ZERO);
    expect(autoRounding(0.6)).toBe(0);
    expect(autoRounding(1)).toBe(0);
  });
});
