// Single entry point to the vectorization engine. UI code must only use this module.
import type { AnalysisReport } from './generated/AnalysisReport';
import type { LayerInfo } from './generated/LayerInfo';
import type { LayerKind } from './generated/LayerKind';
import type { Options } from './generated/Options';
import type { Output } from './generated/Output';
import type { GridFit } from './generated/GridFit';
import type { GridSpec } from './generated/GridSpec';
import type { GuideSet } from './generated/GuideSet';
import type { ShapeList } from './generated/ShapeList';
import type { ZoneSettings } from './generated/ZoneSettings';
import { STALE, type Common, type WorkerRequest, type WorkerResponse } from './protocol';
import { shouldRecycle } from './recycle';

export type { AnalysisReport } from './generated/AnalysisReport';
export type { BaseShape } from './generated/BaseShape';
export type { BaseShapes } from './generated/BaseShapes';
export type { CleanupReport } from './generated/CleanupReport';
export type { CornerEdit } from './generated/CornerEdit';
export type { CornerInfo } from './generated/CornerInfo';
export type { CornerMode } from './generated/CornerMode';
export type { Guide } from './generated/Guide';
export type { GuideKey } from './generated/GuideKey';
export type { GuideKind } from './generated/GuideKind';
export type { GuideStatus } from './generated/GuideStatus';
export type { LayerInfo } from './generated/LayerInfo';
export type { LayerKind } from './generated/LayerKind';
export type { Options } from './generated/Options';
export type { Palette } from './generated/Palette';
export type { Preprocessing } from './generated/Preprocessing';
export type { Detection } from './generated/Detection';
export type { ScriptInput } from './generated/ScriptInput';
export type { InputImage } from './generated/InputImage';
export type { ImageFeatures } from './generated/ImageFeatures';
export type { ShapeCount } from './generated/ShapeCount';
export type { ShapeKinds } from './generated/ShapeKinds';
export type { ShapeList } from './generated/ShapeList';
export type { ShapeStatus } from './generated/ShapeStatus';
export type { ZoneSettings } from './generated/ZoneSettings';
export type { Factors } from './generated/Factors';
export type { GridFit } from './generated/GridFit';
export type { GridSpec } from './generated/GridSpec';
export type { GuideItem } from './generated/GuideItem';
export type { GuideSet } from './generated/GuideSet';
export type { ItemKind } from './generated/ItemKind';
export type { PixelReport } from './generated/PixelReport';
export type { Script } from './generated/Script';
export type { PaletteEdit } from './generated/PaletteEdit';
export type { Output } from './generated/Output';
export type { PixelArtMode } from './generated/PixelArtMode';
export * from './slider';
export type { Stacking } from './generated/Stacking';
export type { Stats } from './generated/Stats';

/** Must mirror `Options::default()` in crates/core/src/options.rs. */
export const DEFAULT_OPTIONS: Options = {
  detail: 0.6,
  smoothness: null,
  minAreaPx: null,
  stacking: 'stacked',
  maxColors: 0,
  paletteEdit: null,
  corners: { mode: 'automatic', sharpCount: null, radius: 0, edits: [] },
  geometry: null,
  scale: null,
  disabledGuides: [],
  forcedGuides: [],
  fillGaps: true,
  denoise: null,
  preprocessing: {
    jpeg: null,
    noiseScale: null,
    pixelArt: 'auto',
    maxCells: 256,
    pixelGrid: null,
    pixelMerge: null,
    cleanStrength: null,
  },
  detection: {
    edges: { input: { blur: 0 }, threshold: null, localThresholds: true },
    strokes: true,
    shapes: {
      enabled: true,
      minSignificance: 0,
      kinds: { segment: true, arc: true, circle: true, ellipse: true, junction: true },
    },
  },
  rounding: null,
  hq: false,
  maxPixels: 0,
  sizeRatio: null,
};

/**
 * The values the engine resolves when a setting is on automatic (mirrors `options.rs`); those
 * driven by the Detail slider come from `driven` (slider.ts).
 */
export const AUTO_VALUES = { noiseScale: 1, edgeThreshold: 1 } as const;

/** Must mirror `ZoneSettings::default()` in crates/core/src/zones.rs. */
export const DEFAULT_ZONE_SETTINGS: ZoneSettings = {
  hueTolerance: 20,
  grayChroma: 0.04,
  minArea: 64,
  image: 'preprocessed',
  blur: 0,
};

export type Result = { output: Output; ms: number };
export type ShapesResult = { shapes: ShapeList; ms: number; memory: number };
export type ReportResult = { report: AnalysisReport; ms: number; memory: number };
export type LayerResult = { info: LayerInfo; data: Uint8Array; ms: number; memory: number };

type Kind = WorkerRequest['type'];
type Done = WorkerResponse & { ok: true };
type Job = { req: WorkerRequest; resolve: (r: Done) => void; reject: (e: Error) => void };

/**
 * Runs vectorizations, and inspections of the analysis, in a Web Worker. Only the most recent
 * request of each kind matters: while one job runs, newer requests replace the queued one of
 * their kind, and superseded promises reject with `SupersededError` (callers should ignore it).
 */
export class Engine {
  #worker = this.#spawn();
  /** Size of the worker's WASM memory at its last answer, and the image it last analyzed. */
  #memory = 0;
  #workerImageId: number | null = null;
  #nextId = 1;
  #nextImageId = 1;
  #imageIds = new WeakMap<ImageData, number>();
  #busy = false;
  #queued: Partial<Record<Kind, Job>> = {};
  #current: (Job & { id: number }) | null = null;
  /** Image and options of the last vectorization: an inspection with the same ones needs no pixels. */
  #analyzed: { imageId: number; options: string } | null = null;

  #spawn(): Worker {
    const worker = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' });
    worker.onmessage = (event: MessageEvent<WorkerResponse>) => this.#answer(event.data);
    return worker;
  }

  /** A new worker in place of the current one, whose WASM memory is then freed. */
  #recycle() {
    this.#worker.terminate();
    this.#worker = this.#spawn();
    this.#memory = 0;
    this.#workerImageId = null;
    this.#analyzed = null;
  }

  #answer(res: WorkerResponse) {
    const current = this.#current;
    this.#current = null;
    this.#busy = false;
    if (res.ok && 'memory' in res) this.#memory = res.memory;
    if (current && current.id === res.id) {
      // The worker now holds the analysis of this request's image and options.
      if (res.ok && current.req.type !== 'snap' && (current.req.type === 'vectorize' || current.req.rgba)) {
        this.#analyzed = { imageId: current.req.imageId, options: JSON.stringify(current.req.options) };
      }
      if (this.#queued[current.req.type]) current.reject(new SupersededError());
      else if (res.ok) current.resolve(res);
      else current.reject(new Error(res.error));
    }
    this.#pump();
  }

  #imageId(image: ImageData): number {
    let imageId = this.#imageIds.get(image);
    if (imageId === undefined) {
      imageId = this.#nextImageId++;
      this.#imageIds.set(image, imageId);
    }
    return imageId;
  }

  #run(req: WorkerRequest): Promise<Done> {
    return new Promise((resolve, reject) => {
      this.#queued[req.type]?.reject(new SupersededError());
      this.#queued[req.type] = { req, resolve, reject };
      this.#pump();
    });
  }

  #request(image: ImageData, options: Options, pixels: boolean) {
    // Copy: the buffer is transferred to the worker.
    return {
      id: this.#nextId++,
      imageId: this.#imageId(image),
      rgba: pixels ? new Uint8ClampedArray(image.data) : null,
      width: image.width,
      height: image.height,
      options: { ...options },
    };
  }

  async vectorize(image: ImageData, options: Options): Promise<Result> {
    const req: WorkerRequest = { ...this.#request(image, options, true), type: 'vectorize' };
    const res = await this.#run(req);
    if (res.type !== 'vectorize') throw new Error('unexpected response');
    return { output: res.output, ms: res.ms };
  }

  /** Whether the worker holds the analysis of `image` with `options` (no pixels to send). */
  #holds(image: ImageData, options: Options): boolean {
    const a = this.#analyzed;
    return a !== null && a.imageId === this.#imageIds.get(image) && a.options === JSON.stringify(options);
  }

  /**
   * An inspection: sent without the pixels when the worker should hold the analysis, and again
   * with them if it no longer does.
   */
  async #inspect(image: ImageData, options: Options, make: (c: Common) => WorkerRequest, pixels = false) {
    const send = (p: boolean) => this.#run(make(this.#request(image, options, p)));
    if (pixels || !this.#holds(image, options)) return send(true);
    try {
      return await send(false);
    } catch (e) {
      if (e instanceof Error && e.message === STALE) return send(true);
      throw e;
    }
  }

  /** What the raster analysis of `image` with `options` measured (docs/UI.md, step 1). */
  async report(image: ImageData, options: Options): Promise<ReportResult> {
    const res = await this.#inspect(image, options, (c) => ({ ...c, type: 'report' }));
    if (res.type !== 'report') throw new Error('unexpected response');
    return { report: res.report, ms: res.ms, memory: res.memory };
  }

  /** One map of the analysis of `image` with `options`. */
  async layer(image: ImageData, options: Options, layer: LayerKind): Promise<LayerResult> {
    const res = await this.#inspect(image, options, (c) => ({ ...c, type: 'layer', layer }), layer === 'blocks');
    if (res.type !== 'layer') throw new Error('unexpected response');
    return { info: res.info, data: res.data, ms: res.ms, memory: res.memory };
  }

  /** The base shapes of stage D of `image` with `options`. */
  async shapes(image: ImageData, options: Options): Promise<ShapesResult> {
    const res = await this.#inspect(image, options, (c) => ({ ...c, type: 'shapes' }));
    if (res.type !== 'shapes') throw new Error('unexpected response');
    return { shapes: res.shapes, ms: res.ms, memory: res.memory };
  }

  /** The guides of the Guide detection step of `image` with `options`, with their relevance. */
  async guides(image: ImageData, options: Options): Promise<GuideSet> {
    const res = await this.#inspect(image, options, (c) => ({ ...c, type: 'guides' }));
    if (res.type !== 'guides') throw new Error('unexpected response');
    return res.guides;
  }

  /**
   * The pixel-art grid of `image` that best fits `guess` (a square drawn around one cell): cell
   * within ±25 %, any phase.
   */
  async snapGrid(image: ImageData, options: Options, guess: GridSpec): Promise<GridFit> {
    const res = await this.#run({ ...this.#request(image, options, true), type: 'snap', guess: { ...guess } });
    if (res.type !== 'snap') throw new Error('unexpected response');
    return res.fit;
  }

  /** The map of the similar-color zones of `image` with `options` and `settings`. */
  async zones(image: ImageData, options: Options, settings: ZoneSettings): Promise<LayerResult> {
    const res = await this.#inspect(image, options, (c) => ({ ...c, type: 'zones', settings: { ...settings } }));
    if (res.type !== 'zones') throw new Error('unexpected response');
    return { info: res.info, data: res.data, ms: res.ms, memory: res.memory };
  }

  #pump() {
    if (this.#busy) return;
    // Vectorizations first: an inspection reads the analysis they make.
    const kind = (['vectorize', 'snap', 'report', 'layer', 'guides', 'shapes', 'zones'] as const).find(
      (k) => this.#queued[k],
    );
    if (!kind) return;
    const job = this.#queued[kind]!;
    delete this.#queued[kind];
    // A new image after a very large one: a new worker, to give the WASM memory back.
    if (job.req.rgba && job.req.type !== 'snap') {
      if (shouldRecycle(this.#memory, job.req.imageId === this.#workerImageId)) this.#recycle();
      this.#workerImageId = job.req.imageId;
    }
    this.#busy = true;
    this.#current = { ...job, id: job.req.id };
    this.#worker.postMessage(job.req, job.req.rgba ? [job.req.rgba.buffer] : []);
  }
}

export class SupersededError extends Error {
  constructor() {
    super('superseded by a newer request');
    this.name = 'SupersededError';
  }
}
