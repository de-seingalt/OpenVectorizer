import { describe, expect, it } from 'vitest';
import { DEFAULT_OPTIONS } from '$lib/engine';
import {
  FILTERS,
  RASTER_TABS,
  SCRIPTS,
  cleanupLevel,
  factorToSlider,
  grainLevel,
  isManual,
  isOn,
  resetFilter,
  setOn,
  SIZE_CHOICES,
  sizeAnalyzed,
  sizeChoice,
  sizeTooSmall,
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

  it('split into the raster tabs, in pipeline order, one view each', () => {
    const ids = (tab: string) => FILTERS.filter((f) => f.tab === tab).map((f) => f.id);
    expect(ids('preparation')).toEqual(['input', 'noise', 'downscale', 'pixelArt', 'cleanup']);
    expect(ids('edges')).toEqual(['edges', 'thresholds', 'busy']);
    expect(ids('shapes')).toEqual(['shapes', 'strokes', 'grid']);
    expect(ids('zones')).toEqual(['zones', 'salient', 'smooth']);
    // Every section is in a raster tab (the overview has no section of its own).
    for (const f of FILTERS) expect(RASTER_TABS).toContain(f.tab);
    // Every script with guides has a minimum relevance, and its guides are its view.
    for (const f of FILTERS.filter((f) => f.script)) {
      expect(SCRIPTS).toContain(f.script);
      expect(f.view).toBe('guides');
    }
    // Two sections never show the same map.
    const maps = FILTERS.map((f) => f.view).filter((v) => v !== 'guides');
    expect(new Set(maps).size).toBe(maps.length);
  });

  it('place factors on a log scale', () => {
    expect(factorToSlider(1)).toBe(0);
    expect(sliderToFactor(factorToSlider(2))).toBe(2);
    expect(sliderToFactor(-2)).toBe(0.25);
  });
});

describe('plain-word statuses', () => {
  it('grade the grain', () => {
    expect(grainLevel(0.5)).toBe('low');
    expect(grainLevel(2)).toBe('low'); // the floor of a JPEG
    expect(grainLevel(8.2)).toBe('some'); // a sharp, textured photo (the door)
    expect(grainLevel(11.2)).toBe('strong'); // the benchmark's noise variant
  });

  it('grade the clean-up by its change over the whole image', () => {
    expect(cleanupLevel(0.04, 3.5)).toBe('none'); // the example drawing
    expect(cleanupLevel(0.9, 2.8)).toBe('light'); // a blurred photo
    expect(cleanupLevel(0.99, 7.1)).toBe('medium'); // the door
    expect(cleanupLevel(1, 11.7)).toBe('strong'); // the benchmark's noise variant
  });
});

describe('image size', () => {
  it('reads the choice back from the options, and resets to automatic', () => {
    const o = structuredClone(DEFAULT_OPTIONS);
    expect(sizeChoice(o)).toBe('auto');
    expect(isManual(o, 'downscale')).toBe(false);
    for (const c of SIZE_CHOICES) {
      o.sizeRatio = c.ratio;
      expect(sizeChoice(o)).toBe(c.id);
    }
    expect(isManual(o, 'downscale')).toBe(true);
    resetFilter(o, 'downscale');
    expect(o.sizeRatio).toBeNull();
  });

  it('gives the size analyzed by each choice, the full size lifting the cap', () => {
    const o = structuredClone(DEFAULT_OPTIONS);
    expect(sizeAnalyzed(o, 'half', 2000, 1356)).toEqual([1000, 678]);
    expect(sizeAnalyzed(o, 'threeQuarters', 2000, 1356)).toEqual([1500, 1017]);
    expect(sizeAnalyzed(o, 'full', 4000, 3000)).toEqual([4000, 3000]);
    const [w, h] = sizeAnalyzed(o, 'auto', 4000, 3000);
    expect(w * h).toBeLessThanOrEqual(4 << 20);
  });

  it('disables the choices that would go below 256 × 256 px', () => {
    expect(sizeTooSmall('half', 960, 639)).toBe(false);
    expect(sizeTooSmall('quarter', 960, 639)).toBe(true);
    expect(sizeTooSmall('full', 100, 100)).toBe(false);
    expect(sizeTooSmall('auto', 100, 100)).toBe(false);
  });
});
