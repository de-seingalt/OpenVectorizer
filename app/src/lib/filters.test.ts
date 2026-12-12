import { describe, expect, it } from 'vitest';
import { DEFAULT_OPTIONS } from '$lib/engine';
import {
  FILTERS,
  SCRIPTS,
  cleanupLevel,
  factorToSlider,
  grainLevel,
  isManual,
  isOn,
  resetFilter,
  setOn,
  sliderToFactor,
} from './filters';

describe('pre-processing filters', () => {
  it('are all on and automatic by default', () => {
    const o = structuredClone(DEFAULT_OPTIONS);
    for (const f of FILTERS) {
      expect(isOn(o, f.id), f.id).toBe(true);
      expect(isManual(o, f.id), f.id).toBe(false);
    }
  });

  it('turn optional filters off and back on to the automatic setting', () => {
    const o = structuredClone(DEFAULT_OPTIONS);
    for (const f of FILTERS.filter((f) => f.role === 'optional')) {
      setOn(o, f.id, false);
      expect(isOn(o, f.id), f.id).toBe(false);
      expect(isManual(o, f.id), f.id).toBe(f.id !== 'cleanup' || o.denoise === 0);
      setOn(o, f.id, true);
      expect(isOn(o, f.id), f.id).toBe(true);
    }
    expect(o).toEqual(DEFAULT_OPTIONS);
  });

  it('reset a manual setting to automatic', () => {
    const o = structuredClone(DEFAULT_OPTIONS);
    o.preprocessing.noiseScale = 2;
    o.detection.shapes.kinds.arc = false;
    for (const id of ['noise', 'shapes'] as const) {
      expect(isManual(o, id)).toBe(true);
      resetFilter(o, id);
      expect(isManual(o, id)).toBe(false);
    }
    expect(o).toEqual(DEFAULT_OPTIONS);
  });

  it('split into the raster filters, in their fixed order, and the guide scripts', () => {
    const ids = (tab: string) => FILTERS.filter((f) => f.tab === tab).map((f) => f.id);
    expect(ids('preprocessing')).toEqual(['input', 'noise', 'downscale', 'pixelArt', 'cleanup']);
    expect(ids('detection')).toEqual(['edges', 'thresholds', 'shapes', 'zones', 'strokes', 'busy', 'grid']);
    // Every script with guides has a minimum relevance, and the guides are their first view.
    for (const f of FILTERS.filter((f) => f.script)) {
      expect(SCRIPTS).toContain(f.script);
      expect(f.views[0]).toBe('guides');
    }
  });

  it('place factors on a log scale', () => {
    expect(factorToSlider(1)).toBe(0);
    expect(sliderToFactor(factorToSlider(2))).toBe(2);
    expect(sliderToFactor(-2)).toBe(0.25);
  });
});

describe('plain-word statuses', () => {
  it('grade the grain', () => {
    expect(grainLevel(0.6)).toBe('low');
    expect(grainLevel(2.5)).toBe('some');
    expect(grainLevel(8.2)).toBe('strong');
  });

  it('grade the clean-up by its change over the whole image', () => {
    expect(cleanupLevel(0.01, 2)).toBe('none');
    expect(cleanupLevel(0.5, 2)).toBe('light');
    expect(cleanupLevel(0.75, 4.9)).toBe('medium');
    expect(cleanupLevel(0.99, 7.1)).toBe('strong');
  });
});
