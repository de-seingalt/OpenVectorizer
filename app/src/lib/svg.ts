// Pure helpers on the SVG documents the engine returns.

/**
 * The parts of a result document the viewer needs to draw it inline: its view box and its
 * content without the root `<svg>` element. Above the pixel cap of the quality mode the engine
 * traces a reduced image and keeps the reduced coordinates under a view box of the reduced size
 * (`viewBox="0 0 w h" width="W" height="H"`): the content must be drawn through that view box,
 * stretched to the image, never as if it were in the image's pixels.
 */
export function svgParts(svg: string): { viewBox: string | null; inner: string } {
  const start = svg.indexOf('<svg');
  const open = start < 0 ? -1 : svg.indexOf('>', start);
  const close = svg.lastIndexOf('</svg>');
  if (open < 0 || close < open) return { viewBox: null, inner: '' };
  const root = svg.slice(start, open);
  const viewBox = /\sviewBox\s*=\s*["']([^"']*)["']/.exec(root)?.[1]?.trim() ?? null;
  return { viewBox: viewBox || null, inner: svg.slice(open + 1, close) };
}
