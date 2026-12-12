// Messages between the engine (index.ts) and its Web Worker (worker.ts).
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

export type Common = {
  id: number;
  /** Same id = same pixels: the analysis of stages A–F″ may be reused. */
  imageId: number;
  /** The pixels; an inspection may leave them out when the analysis is known to be current. */
  rgba: Uint8ClampedArray | null;
  width: number;
  height: number;
  options: Partial<Options>;
};

export type WorkerRequest =
  | (Common & { type: 'vectorize' })
  | (Common & { type: 'report' })
  | (Common & { type: 'layer'; layer: LayerKind })
  | (Common & { type: 'shapes' })
  | (Common & { type: 'guides' })
  | (Common & { type: 'snap'; guess: GridSpec })
  | (Common & { type: 'zones'; settings: ZoneSettings });

export type WorkerResponse =
  | { id: number; ok: true; type: 'vectorize'; output: Output; ms: number; memory: number }
  | { id: number; ok: true; type: 'report'; report: AnalysisReport; ms: number; memory: number }
  | { id: number; ok: true; type: 'layer'; info: LayerInfo; data: Uint8Array; ms: number; memory: number }
  | { id: number; ok: true; type: 'zones'; info: LayerInfo; data: Uint8Array; ms: number; memory: number }
  | { id: number; ok: true; type: 'shapes'; shapes: ShapeList; ms: number; memory: number }
  | { id: number; ok: true; type: 'guides'; guides: GuideSet; ms: number; memory: number }
  | { id: number; ok: true; type: 'snap'; fit: GridFit; ms: number }
  | { id: number; ok: false; error: string };

/** Error of an inspection sent without pixels when the worker no longer holds its analysis. */
export const STALE = 'stale analysis';
