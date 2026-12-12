import { describe, expect, it } from 'vitest';
import { RECYCLE_BYTES, shouldRecycle } from './recycle';

describe('shouldRecycle', () => {
  it('keeps the worker for the same image, however large its memory', () => {
    expect(shouldRecycle(4 * RECYCLE_BYTES, true)).toBe(false);
  });
  it('keeps the worker for a new image after a normal one', () => {
    expect(shouldRecycle(RECYCLE_BYTES, false)).toBe(false);
    expect(shouldRecycle(64 * 2 ** 20, false)).toBe(false);
  });
  it('replaces the worker for a new image after a very large one', () => {
    expect(shouldRecycle(RECYCLE_BYTES + 1, false)).toBe(true);
  });
});
