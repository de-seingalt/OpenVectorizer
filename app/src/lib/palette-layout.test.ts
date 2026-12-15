import { describe, expect, it } from 'vitest';
import { areaHeight, groupRadius, hit, matchGroups, shadeRadii } from './palette-layout';

describe('palette layout', () => {
  it('sizes colors by their share and keeps the shades inside', () => {
    expect(groupRadius(0)).toBe(24);
    expect(groupRadius(1)).toBe(60);
    for (const pixels of [[1], [5, 1], [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]]) {
      const r = 30;
      const radii = shadeRadii(r, pixels);
      const area = radii.reduce((n, q) => n + q * q, 0);
      expect(area).toBeLessThanOrEqual(0.45 * r * r + 12 * 25); // the 5 px floor may exceed it
      radii.forEach((q) => expect(q).toBeLessThanOrEqual(r * 0.5));
    }
    expect(areaHeight(0, [60])).toBe(144);
    expect(areaHeight(100, Array(20).fill(60))).toBe(420);
  });

  it('finds the bubble under the pointer', () => {
    const a = { x: 0, y: 0, r: 10 };
    const b = { x: 15, y: 0, r: 10 };
    expect(hit([a, b], 2, 0)).toBe(a);
    expect(hit([a, b], 12, 0)).toBe(b);
    expect(hit([a, b], 0, 30)).toBeUndefined();
    expect(hit([{ x: 0, y: 0, r: 0 }], 0, 0)).toBeUndefined();
  });

  it('keeps the identity of the colors across palettes', () => {
    let n = 100;
    const fresh = () => n++;
    const previous = [
      { id: 1, members: new Set([0, 1]) },
      { id: 2, members: new Set([2]) },
      { id: 3, members: new Set([3]) },
    ];
    // Shade 2 moved into color 1 (color 2 is gone); a new color appeared.
    expect(matchGroups(previous, [[0, 1, 2], [3], [4]], fresh)).toEqual([1, 3, 100]);
    // A split: the larger part keeps the id.
    expect(matchGroups([{ id: 7, members: new Set([0, 1, 2]) }], [[2], [0, 1]], fresh)).toEqual([101, 7]);
  });
});
