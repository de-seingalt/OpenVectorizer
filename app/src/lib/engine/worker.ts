/// <reference lib="webworker" />
// Runs the WASM engine off the main thread so the UI never freezes.
import init, { Analysis, block_layer, snap_grid, type Layer } from './pkg/openvectorizer_wasm.js';
import type { AnalysisReport } from './generated/AnalysisReport';
import type { LayerInfo } from './generated/LayerInfo';
import type { Output } from './generated/Output';
import type { GridFit } from './generated/GridFit';
import type { GuideSet } from './generated/GuideSet';
import type { ShapeList } from './generated/ShapeList';
import { STALE, type WorkerRequest, type WorkerResponse } from './protocol';

const ready = init();

// The analysis of the current image (docs/ALGORITHM.md §14.6): moving Geometry, Scale or
// Smoothness, or editing a corner or a guide, only traces again; changing a filter of step 1
// renews it, keeping the stages that filter does not reach. The previous image's is freed
// explicitly: the WASM memory is never given back.
let current: { imageId: number; analysis: Analysis } | null = null;

function analysisFor(req: WorkerRequest): Analysis {
  const { imageId, rgba, width, height, options } = req;
  if (current && current.imageId === imageId && current.analysis.reusable(options)) return current.analysis;
  if (!rgba) throw new Error(STALE);
  const pixels = new Uint8Array(rgba.buffer);
  if (current && current.imageId === imageId) {
    try {
      current.analysis.renew(pixels, width, height, options);
      return current.analysis;
    } catch (e) {
      current.analysis.free();
      current = null;
      throw e;
    }
  }
  current?.analysis.free();
  current = null;
  current = { imageId, analysis: new Analysis(pixels, width, height, options) };
  return current.analysis;
}

/** Moves the bytes of a layer out of the WASM memory and frees it. */
function take(layer: Layer): { info: LayerInfo; data: Uint8Array } {
  try {
    return { info: layer.info() as LayerInfo, data: layer.take_data() };
  } finally {
    layer.free();
  }
}

async function handle(req: WorkerRequest): Promise<WorkerResponse> {
  const { memory } = await ready;
  const t0 = performance.now();
  const ms = () => performance.now() - t0;
  switch (req.type) {
    case 'vectorize': {
      const output = analysisFor(req).vectorize(req.options) as Output;
      return { id: req.id, ok: true, type: 'vectorize', output, ms: ms(), memory: memory.buffer.byteLength };
    }
    case 'report': {
      const report = analysisFor(req).report() as AnalysisReport;
      return { id: req.id, ok: true, type: 'report', report, ms: ms(), memory: memory.buffer.byteLength };
    }
    case 'layer': {
      // The JPEG blocks are measured on the source pixels, before any reduction.
      const layer =
        req.layer === 'blocks' && req.rgba
          ? block_layer(new Uint8Array(req.rgba.buffer), req.width, req.height)
          : analysisFor(req).layer(req.layer);
      const { info, data } = take(layer);
      return { id: req.id, ok: true, type: 'layer', info, data, ms: ms(), memory: memory.buffer.byteLength };
    }
    case 'zones': {
      const { info, data } = take(analysisFor(req).zones(req.settings));
      return { id: req.id, ok: true, type: 'zones', info, data, ms: ms(), memory: memory.buffer.byteLength };
    }
    case 'shapes': {
      const shapes = analysisFor(req).shapes() as ShapeList;
      return { id: req.id, ok: true, type: 'shapes', shapes, ms: ms(), memory: memory.buffer.byteLength };
    }
    case 'guides': {
      const guides = analysisFor(req).guides() as GuideSet;
      return { id: req.id, ok: true, type: 'guides', guides, ms: ms(), memory: memory.buffer.byteLength };
    }
    case 'snap': {
      if (!req.rgba) throw new Error('snap: no pixels');
      const fit = snap_grid(new Uint8Array(req.rgba.buffer), req.width, req.height, req.guess) as GridFit;
      return { id: req.id, ok: true, type: 'snap', fit, ms: ms() };
    }
  }
}

self.onmessage = async (event: MessageEvent<WorkerRequest>) => {
  let response: WorkerResponse;
  try {
    response = await handle(event.data);
  } catch (e) {
    response = { id: event.data.id, ok: false, error: e instanceof Error ? e.message : String(e) };
  }
  self.postMessage(
    response,
    response.ok && (response.type === 'layer' || response.type === 'zones') ? [response.data.buffer] : [],
  );
};
