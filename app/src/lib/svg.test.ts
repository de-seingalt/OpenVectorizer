import { describe, expect, it } from 'vitest';
import { svgParts } from './svg';

describe('svgParts', () => {
  it('keeps the view box of a result at the image size', () => {
    const svg =
      '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 32" width="64" height="32"><path d="M0 0H64V32H0Z" fill="#fff"/></svg>';
    expect(svgParts(svg)).toEqual({ viewBox: '0 0 64 32', inner: '<path d="M0 0H64V32H0Z" fill="#fff"/>' });
  });

  it('keeps the reduced view box of a result traced above the pixel cap', () => {
    // The engine traced a 256 × 256 reduction of a 512 × 512 image: the paths are in the
    // reduced coordinates and only the view box maps them onto the image.
    const svg =
      '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="512" height="512" preserveAspectRatio="none"><path d="M0 0H256V256H0Z"/></svg>';
    const parts = svgParts(svg);
    expect(parts.viewBox).toBe('0 0 256 256');
    expect(parts.inner).toBe('<path d="M0 0H256V256H0Z"/>');
  });

  it('reads documents without a view box or with a prolog', () => {
    expect(svgParts('<?xml version="1.0"?>\n<svg width="2" height="2"><g/></svg>')).toEqual({
      viewBox: null,
      inner: '<g/>',
    });
    expect(svgParts('not an svg')).toEqual({ viewBox: null, inner: '' });
  });
});
