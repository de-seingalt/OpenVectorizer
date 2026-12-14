import { describe, expect, it } from 'vitest';
import { coverage, heatColor, heatValue, render } from './analysis';
import type { LayerInfo } from '$lib/engine';

const info = (over: Partial<LayerInfo>): LayerInfo => ({
  kind: 'noise',
  width: 2,
  height: 1,
  cell: 1,
  imageWidth: 2,
  imageHeight: 1,
  encoding: 'heat',
  min: 0,
  max: 10,
  log: false,
  gain: 1,
  counts: [],
  legend: [],
  salient: null,
  smooth: null,
  ...over,
});

describe('analysis layers', () => {
  it('maps heat bytes back to values, linearly or on a log scale', () => {
    expect(heatValue(info({}), 1)).toBe(0);
    expect(heatValue(info({}), 255)).toBe(10);
    expect(heatValue(info({ min: 1, max: 100, log: true }), 128)).toBeCloseTo(10, 5);
  });

  it('leaves byte 0 transparent and colors the others', () => {
    // ImageData is a browser type: a minimal stand-in for Node.
    globalThis.ImageData ??= class {
      data: Uint8ClampedArray;
      constructor(
        public width: number,
        public height: number,
      ) {
        this.data = new Uint8ClampedArray(width * height * 4);
      }
    } as unknown as typeof ImageData;
    const img = render(info({}), new Uint8Array([0, 255]));
    expect([...img.data.slice(0, 4)]).toEqual([0, 0, 0, 0]);
    expect([...img.data.slice(4, 8)]).toEqual([...heatColor(1), 255]);
    const classes = render(info({ kind: 'status', encoding: 'classes' }), new Uint8Array([1, 2]));
    expect([...classes.data.slice(0, 4)]).toEqual([0x16, 0xa3, 0x4a, 255]);
  });

  it('reports how far a grid of tiles reaches over the image', () => {
    expect(coverage(info({ width: 3, height: 2, cell: 32, imageWidth: 80, imageHeight: 64 }))).toEqual([1.2, 1]);
  });
});
