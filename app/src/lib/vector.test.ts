import { describe, expect, it } from 'vitest';
import { VECTOR_TABS } from './filters';
import { GEOMETRY_KINDS, REGULARITY_KINDS, REPAIR_KINDS, VECTOR_SECTIONS, vectorView } from './vector';

describe('vector sections', () => {
  it('belong to one tab each, and each has its own view', () => {
    const all = VECTOR_TABS.flatMap((tab) => VECTOR_SECTIONS[tab]);
    expect(new Set(all).size).toBe(all.length);
    expect(vectorView('boundaries')).toEqual({ layer: 'status' });
    expect(vectorView('corners')).toEqual({ guides: [], corners: true });
    expect(vectorView(null)).toEqual({ guides: [], corners: false });
  });

  it('follow the order of the chain (docs/research/14-linear-chain.md §2)', () => {
    expect([...VECTOR_TABS]).toEqual(['palette', 'regions', 'tracing', 'finishing']);
    expect(VECTOR_SECTIONS.palette).toEqual(['palette', 'smallest']);
    expect(VECTOR_SECTIONS.regions).toEqual(['repair', 'small']);
    expect(VECTOR_SECTIONS.finishing.at(-1)).toBe('seams');
  });

  it('draw disjoint kinds of guides', () => {
    const kinds = [...GEOMETRY_KINDS, ...REPAIR_KINDS, ...REGULARITY_KINDS];
    expect(new Set(kinds).size).toBe(kinds.length);
  });
});
