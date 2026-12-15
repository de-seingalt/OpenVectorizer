// The sections of the Expert mode's raster tabs (docs/UI.md §9): the filters of Preparation and
// the scripts that find guides on the raster, in pipeline order, each in one tab, whether the
// rest of the pipeline needs it, how it is turned off, and its one view.
import { DEFAULT_OPTIONS, MIN_PIXEL_CAP, analyzedPixels, type LayerKind, type Options, type Script } from '$lib/engine';

export type FilterId =
  | 'input'
  | 'noise'
  | 'downscale'
  | 'pixelArt'
  | 'cleanup'
  | 'edges'
  | 'thresholds'
  | 'busy'
  | 'shapes'
  | 'strokes'
  | 'grid'
  | 'zones'
  | 'salient'
  | 'smooth';

/**
 * What the viewer shows: the image alone, a map of the analysis (or the image with the filter
 * applied) over it, or the guides of a script over the image it reads.
 */
export type View = 'original' | 'guides' | LayerKind;

/**
 * How a filter takes part: `required` filters cannot be turned off (the rest of the pipeline
 * reads what they measure), `optional` ones have a switch, `inspection` ones only measure.
 */
export type Role = 'required' | 'optional' | 'inspection';

/** The tabs of the Expert mode: the raster ones, then the vector ones (docs/UI.md §9). */
export const RASTER_TABS = ['preparation', 'edges', 'shapes', 'zones', 'overview'] as const;
export const VECTOR_TABS = ['palette', 'regions', 'tracing', 'finishing'] as const;
export type RasterTab = (typeof RASTER_TABS)[number];
export type VectorTab = (typeof VECTOR_TABS)[number];
export type ExpertTab = RasterTab | VectorTab;
export const isRasterTab = (tab: ExpertTab): tab is RasterTab => (RASTER_TABS as readonly string[]).includes(tab);

export type Filter = {
  id: FilterId;
  tab: RasterTab;
  role: Role;
  /** Its one view, shown while the section is open. */
  view: View;
  /** The script whose guides it produces. */
  script?: Script;
  /** Not used when the image is pixel art (its own pipeline, docs/ALGORITHM.md §4.1). */
  skippedInPixelArt?: boolean;
  /** Shown only when the image is pixel art. */
  pixelArtOnly?: boolean;
};

export const FILTERS: readonly Filter[] = [
  // The chain's order (docs/research/14-linear-chain.md §2): pixel art reads the full-size input,
  // the grain is measured on the image at the size analyzed.
  { id: 'input', tab: 'preparation', role: 'required', view: 'blocks' },
  { id: 'pixelArt', tab: 'preparation', role: 'optional', view: 'pixelArt' },
  { id: 'downscale', tab: 'preparation', role: 'required', view: 'analyzed' },
  { id: 'noise', tab: 'preparation', role: 'required', view: 'noise' },
  { id: 'cleanup', tab: 'preparation', role: 'optional', view: 'cleaned', skippedInPixelArt: true },
  // The JPEG noise tolerance comes first: it sets where the edges below can be found.
  { id: 'thresholds', tab: 'edges', role: 'optional', view: 'thresholds', skippedInPixelArt: true },
  { id: 'edges', tab: 'edges', role: 'required', view: 'guides', script: 'edges', skippedInPixelArt: true },
  { id: 'busy', tab: 'edges', role: 'inspection', view: 'busy', skippedInPixelArt: true },
  { id: 'shapes', tab: 'shapes', role: 'optional', view: 'guides', script: 'shapes', skippedInPixelArt: true },
  { id: 'strokes', tab: 'shapes', role: 'optional', view: 'guides', script: 'strokes', skippedInPixelArt: true },
  { id: 'grid', tab: 'shapes', role: 'inspection', view: 'guides', script: 'grid', pixelArtOnly: true },
  { id: 'zones', tab: 'zones', role: 'inspection', view: 'zones' },
  { id: 'salient', tab: 'zones', role: 'inspection', view: 'salient' },
  { id: 'smooth', tab: 'zones', role: 'inspection', view: 'smooth' },
];

/**
 * The maps of the raster analyses that the Overview can show under the guides, one at a time:
 * those of the Edges, Shapes and Zones tabs (Preparation has its own tab; the Overview's image is
 * its result).
 */
export const OVERVIEW_MAPS = [
  'zones',
  'salient',
  'smooth',
  'busy',
  'thresholds',
] as const satisfies readonly FilterId[];
export type OverviewMap = (typeof OVERVIEW_MAPS)[number];

/** The scripts of the Guide detection step, in the order of `GuideSet.autoMinRelevance`. */
export const SCRIPTS = ['edges', 'shapes', 'strokes', 'grid'] as const satisfies readonly Script[];
export const scriptIndex = (s: Script) => SCRIPTS.indexOf(s);

/** Whether the optional filter `id` is on in `o`. */
export function isOn(o: Options, id: FilterId): boolean {
  switch (id) {
    case 'cleanup':
      // Automatic (the image's signature may still leave it off), or a strength set by hand.
      return o.preprocessing.cleanStrength !== 0;
    case 'pixelArt':
      return o.preprocessing.pixelArt !== 'off';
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
      o.preprocessing.cleanStrength = on ? null : 0;
      break;
    case 'pixelArt':
      // Off forces it off; on goes back to automatic (a grid found, or a small image).
      o.preprocessing.pixelArt = on ? 'auto' : 'off';
      if (on) o.preprocessing.pixelGrid = null;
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

/** The kinds of base shapes, in the order of the list (junctions belong to the Tracing step). */
export const SHAPE_KINDS = ['segment', 'arc', 'circle', 'ellipse'] as const;
export type ShapeKind = (typeof SHAPE_KINDS)[number];

/** Whether the settings of filter `id` differ from the automatic ones. */
export function isManual(o: Options, id: FilterId): boolean {
  const p = o.preprocessing;
  const d = DEFAULT_OPTIONS.preprocessing;
  switch (id) {
    case 'input':
      return p.jpeg !== null;
    case 'pixelArt':
      return (
        p.pixelArt !== d.pixelArt ||
        p.maxCells !== d.maxCells ||
        p.pixelGrid !== null ||
        p.pixelMerge !== null ||
        o.rounding !== null
      );
    case 'noise':
      return p.noiseScale !== null;
    case 'downscale':
      return o.sizeRatio !== null;
    case 'cleanup':
      return p.cleanStrength !== null;
    case 'edges':
      return (
        o.detection.edges.threshold !== null ||
        JSON.stringify(o.detection.edges.input) !== JSON.stringify(DEFAULT_OPTIONS.detection.edges.input)
      );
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
      break;
    case 'pixelArt':
      p.pixelArt = d.pixelArt;
      p.maxCells = d.maxCells;
      p.pixelGrid = null;
      p.pixelMerge = null;
      o.rounding = null;
      break;
    case 'noise':
      p.noiseScale = null;
      break;
    case 'downscale':
      o.sizeRatio = null;
      break;
    case 'cleanup':
      p.cleanStrength = null;
      break;
    case 'edges':
      o.detection.edges.threshold = null;
      o.detection.edges.input = structuredClone(DEFAULT_OPTIONS.detection.edges.input);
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

// Image size: the voluntary reduction (docs/UI.md §9.3, item 1).

/** The choices of Image size: automatic (the engine's cap), then a ratio of the side. */
export const SIZE_CHOICES = [
  { id: 'auto', ratio: null },
  { id: 'full', ratio: 1 },
  { id: 'threeQuarters', ratio: 0.75 },
  { id: 'half', ratio: 0.5 },
  { id: 'third', ratio: 1 / 3 },
  { id: 'quarter', ratio: 0.25 },
] as const;
export type SizeChoice = (typeof SIZE_CHOICES)[number]['id'];

/** The choice of Image size that `o` holds (a ratio set elsewhere reads as the nearest one). */
export function sizeChoice(o: Pick<Options, 'sizeRatio'>): SizeChoice {
  const r = o.sizeRatio;
  if (r === null) return 'auto';
  let best: { id: SizeChoice; ratio: number } = { id: 'full', ratio: 1 };
  for (const c of SIZE_CHOICES) if (c.ratio !== null && Math.abs(c.ratio - r) < Math.abs(best.ratio - r)) best = c;
  return best.id;
}

/** The size analyzed with the choice `id` for an image of `width` × `height` px. */
export function sizeAnalyzed(
  o: Pick<Options, 'maxPixels'>,
  id: SizeChoice,
  width: number,
  height: number,
): [number, number] {
  const ratio = SIZE_CHOICES.find((c) => c.id === id)?.ratio ?? null;
  const pixels = width * height;
  const analyzed = analyzedPixels({ maxPixels: o.maxPixels, sizeRatio: ratio }, pixels);
  if (analyzed >= pixels) return [width, height];
  const k = Math.sqrt(analyzed / pixels);
  return [Math.max(1, Math.floor(width * k)), Math.max(1, Math.floor(height * k))];
}

/** Whether the choice `id` would go below the smallest size (256 × 256 px): then it is offered disabled. */
export function sizeTooSmall(id: SizeChoice, width: number, height: number): boolean {
  const ratio = SIZE_CHOICES.find((c) => c.id === id)?.ratio ?? null;
  return ratio !== null && ratio < 1 && width * height * ratio * ratio < MIN_PIXEL_CAP;
}

/** A factor as a slider position: log₂, so that ×½ and ×2 are as far from ×1. */
export const factorToSlider = (f: number) => Math.log2(f);
export const sliderToFactor = (v: number) => Math.round(Math.pow(2, v) * 100) / 100;

// Statuses of the Pre-processing filters in plain words (docs/UI.md §8).

/**
 * Mean noise of the color channels (8-bit codes) under which grain is low, and from which it is
 * strong [calibration]: measured on the 23 benchmark photos × 6 variants (docs/UI.md §8, item 9).
 * A JPEG has a floor of 2 and clean photos read 2.0–3.5 when smooth; textured clean photos read
 * up to 9.5 (p90 9.47: texture counts as noise); the `noise` variant reads 9.8–14.5 (p10 9.76).
 */
const GRAIN_LEVELS = [3, 9.5] as const;
export type GrainLevel = 'low' | 'some' | 'strong';

/** How grainy the image is, from the mean noise of its color channels (8-bit codes). */
export function grainLevel(meanNoise: number): GrainLevel {
  if (meanNoise < GRAIN_LEVELS[0]) return 'low';
  return meanNoise < GRAIN_LEVELS[1] ? 'some' : 'strong';
}

/**
 * Mean change of the clean-up over the whole image (RGB distance, 8-bit codes) under which it
 * changes nothing visible, is light, is medium; strong above [calibration]: measured on the 23
 * benchmark photos × 6 variants (docs/UI.md §8, item 9). Drawings change by less than 0.25
 * (antialiased edges only: the example image 0.14); blurred photos 0.9–3.7; clean photos
 * 1.2–7.9 (median 4.75); the `noise` variant 10.9–12.3.
 */
const CLEANUP_LEVELS = [0.25, 3, 9] as const;
export type CleanupLevel = 'none' | 'light' | 'medium' | 'strong';

/** How much the clean-up changed: `changed` share of the pixels, `meanChange` their mean change. */
export function cleanupLevel(changed: number, meanChange: number): CleanupLevel {
  const change = changed * meanChange;
  if (change < CLEANUP_LEVELS[0]) return 'none';
  if (change < CLEANUP_LEVELS[1]) return 'light';
  return change < CLEANUP_LEVELS[2] ? 'medium' : 'strong';
}
