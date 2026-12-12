// When to replace the Web Worker of the engine (docs/research/09-memory.md, item 3d). A WASM
// memory grows and is never given back: after a very large image, the worker keeps the memory of
// its peak for the rest of the session. Its analysis is only worth keeping for the same image, so
// a new image after a large one starts in a new worker, which frees that memory.

/** Memory of the worker's WASM module above which a new image gets a new worker (bytes). */
export const RECYCLE_BYTES = 512 * 2 ** 20;

/**
 * Whether to replace the worker before sending a request: `memory` is the size of its WASM memory
 * at its last answer, `sameImage` whether the request is for the image it last analyzed.
 */
export function shouldRecycle(memory: number, sameImage: boolean): boolean {
  return !sameImage && memory > RECYCLE_BYTES;
}
