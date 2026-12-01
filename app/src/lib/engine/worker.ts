/// <reference lib="webworker" />
// Runs the WASM engine off the main thread so the UI never freezes.
import init, { Analysis, vectorize } from './pkg/openvectorizer_wasm.js';
import type { Options } from './generated/Options';
import type { Output } from './generated/Output';

export type WorkerRequest = {
  id: number;
  /** Same id = same pixels: the analysis of stages A–F″ may be reused. */
  imageId: number;
  rgba: Uint8ClampedArray;
  width: number;
  height: number;
  options: Partial<Options>;
};

export type WorkerResponse =
  { id: number; ok: true; output: Output; ms: number } | { id: number; ok: false; error: string };

const ready = init();

// The analysis of the current image (docs/ALGORITHME.md §14.6): moving Geometry, Scale or
// Smoothness, or editing a corner or a guide, only traces again. The previous one is freed
// explicitly: the WASM memory is never given back.
let current: { imageId: number; analysis: Analysis } | null = null;

function trace(req: WorkerRequest): Output {
  const { imageId, rgba, width, height, options } = req;
  if (options.preset === 'photo') return vectorize(new Uint8Array(rgba.buffer), width, height, options) as Output;
  if (!current || current.imageId !== imageId || !current.analysis.reusable(options)) {
    current?.analysis.free();
    current = null;
    current = { imageId, analysis: new Analysis(new Uint8Array(rgba.buffer), width, height, options) };
  }
  return current.analysis.vectorize(options) as Output;
}

self.onmessage = async (event: MessageEvent<WorkerRequest>) => {
  const { id } = event.data;
  try {
    await ready;
    const t0 = performance.now();
    const output = trace(event.data);
    const response: WorkerResponse = { id, ok: true, output, ms: performance.now() - t0 };
    self.postMessage(response);
  } catch (e) {
    const response: WorkerResponse = { id, ok: false, error: e instanceof Error ? e.message : String(e) };
    self.postMessage(response);
  }
};
