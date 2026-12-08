// The filters of step 1, pre-processing (docs/UI.md §3.1): in pipeline order, whether the rest
// of the pipeline needs them, how each is turned off, and which views of the viewer help tune it.
import { AUTO_VALUES, DEFAULT_OPTIONS, type GuideKind, type LayerKind, type Options } from '$lib/engine';

export type FilterId = 'input' | 'noise' | 'cleanup' | 'edges' | 'thresholds' | 'strokes' | 'shapes' | 'busy' | 'zones';

/**
 * What the viewer shows for a filter: the image alone, a map of the analysis (or the image with
 * the filter applied) over it, the base shapes as vectors, or the similar-color zones.
 */
export type View = 'original' | 'shapes' | LayerKind;

/**
 * How a filter takes part: `required` filters cannot be turned off (the rest of the pipeline
 * reads what they measure), `optional` ones have a switch, `inspection` ones only measure.
 */
export type Role = 'required' | 'optional' | 'inspection';

export type Filter = {
  id: FilterId;
  role: Role;
  /** Views offered, the most useful first (the one shown when the filter is selected). */
  views: readonly View[];
};

export const FILTERS: readonly Filter[] = [
  { id: 'input', role: 'required', views: ['blocks', 'original'] },
  { id: 'noise', role: 'required', views: ['noise'] },
  { id: 'cleanup', role: 'optional', views: ['cleaned', 'removed'] },
  { id: 'edges', role: 'required', views: ['edges', 'blur', 'status'] },
  { id: 'thresholds', role: 'optional', views: ['thresholds'] },
  { id: 'strokes', role: 'optional', views: ['ridges'] },
  { id: 'shapes', role: 'optional', views: ['shapes'] },
  { id: 'busy', role: 'inspection', views: ['busy'] },
  { id: 'zones', role: 'inspection', views: ['zones'] },
];

/** Whether the optional filter `id` is on in `o`. */
export function isOn(o: Options, id: FilterId): boolean {
  switch (id) {
    case 'cleanup':
      return (o.denoise ?? AUTO_VALUES.denoise) > 0;
    case 'thresholds':
      return o.detection.edges.localThresholds;
    case 'strokes':
      return o.detection.strokes;
    case 'shapes':
      return o.detection.shapes.enabled;
    default:
      return true;
  }
}

/** Turns the optional filter `id` on or off in `o` (on: back to the automatic setting). */
export function setOn(o: Options, id: FilterId, on: boolean) {
  switch (id) {
    case 'cleanup':
      o.denoise = on ? null : 0;
      break;
    case 'thresholds':
      o.detection.edges.localThresholds = on;
      break;
    case 'strokes':
      o.detection.strokes = on;
      break;
    case 'shapes':
      o.detection.shapes = { ...o.detection.shapes, enabled: on };
      break;
  }
}

/** The kinds of base shapes, in the order of the list. */
export const SHAPE_KINDS = ['segment', 'corner', 'arc', 'circle', 'ellipse', 'junction'] as const;
export type ShapeKind = (typeof SHAPE_KINDS)[number] & GuideKind;

/** Whether the settings of filter `id` differ from the automatic ones. */
export function isManual(o: Options, id: FilterId): boolean {
  const p = o.preprocessing;
  const d = DEFAULT_OPTIONS.preprocessing;
  switch (id) {
    case 'input':
      return p.jpeg !== null || p.pixelArt !== d.pixelArt;
    case 'noise':
      return p.noiseScale !== null;
    case 'cleanup':
      return o.denoise !== null;
    case 'edges':
      return o.detection.edges.threshold !== null;
    case 'thresholds':
      return o.detection.edges.localThresholds !== DEFAULT_OPTIONS.detection.edges.localThresholds;
    case 'strokes':
      return o.detection.strokes !== DEFAULT_OPTIONS.detection.strokes;
    case 'shapes':
      return JSON.stringify(o.detection.shapes) !== JSON.stringify(DEFAULT_OPTIONS.detection.shapes);
    default:
      return false;
  }
}

/** Puts the settings of filter `id` back on automatic. */
export function resetFilter(o: Options, id: FilterId) {
  const p = o.preprocessing;
  const d = DEFAULT_OPTIONS.preprocessing;
  switch (id) {
    case 'input':
      p.jpeg = null;
      p.pixelArt = d.pixelArt;
      break;
    case 'noise':
      p.noiseScale = null;
      break;
    case 'cleanup':
      o.denoise = null;
      break;
    case 'edges':
      o.detection.edges.threshold = null;
      break;
    case 'thresholds':
      o.detection.edges.localThresholds = DEFAULT_OPTIONS.detection.edges.localThresholds;
      break;
    case 'strokes':
      o.detection.strokes = DEFAULT_OPTIONS.detection.strokes;
      break;
    case 'shapes':
      o.detection.shapes = structuredClone(DEFAULT_OPTIONS.detection.shapes);
      break;
  }
}

/** A factor as a slider position: log₂, so that ×½ and ×2 are as far from ×1. */
export const factorToSlider = (f: number) => Math.log2(f);
export const sliderToFactor = (v: number) => Math.round(Math.pow(2, v) * 100) / 100;
