import { describe, expect, it } from 'vitest';
import { DEFAULT_OPTIONS, resolved } from '$lib/engine';
import { overrides, resetOverrides } from './overrides';

describe('manual overrides', () => {
  it('are kept when the slider moves, counted, and reset together', () => {
    const o = structuredClone(DEFAULT_OPTIONS);
    expect(overrides(o)).toEqual([]);
    o.minAreaPx = 10;
    o.geometry = 0.9;
    o.preprocessing.pixelArt = 'off';
    o.detail = 0.1;
    expect(resolved(o).minAreaPx).toBe(10);
    expect(resolved(o).geometry).toBe(0.9);
    expect(overrides(o)).toEqual(['minAreaPx', 'geometry', 'pixelArt']);
    resetOverrides(o);
    expect(overrides(o)).toEqual([]);
    expect(o.detail).toBe(0.1);
    expect(resolved(o).minAreaPx).toBe(32);
  });
});
