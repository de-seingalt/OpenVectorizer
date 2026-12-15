/**
 * Geometry of the palette editor's bubbles: sizes, hit tests, and how bubbles keep their identity
 * (and so their position) when the engine sends a new palette. The motion itself is in
 * `PaletteEditor.svelte` (d3-force); everything here is pure and tested.
 */

export type Circle = { x: number; y: number; r: number };

/** Radius of a color bubble from its share of the image's pixels (24 to 60 px). */
export function groupRadius(share: number): number {
  return Math.round(24 + 36 * Math.sqrt(Math.max(0, Math.min(1, share))));
}

/**
 * Radii of the shade bubbles inside a color bubble of radius `r`, from their pixel counts: larger
 * shades are larger, and together they fill at most 45 % of the color bubble so they always fit.
 */
export function shadeRadii(r: number, pixels: number[]): number[] {
  const total = pixels.reduce((n, p) => n + p, 0) || 1;
  const raw = pixels.map((p) => Math.max(6, Math.min(r * 0.5, r * 0.6 * Math.sqrt(p / total))));
  const area = raw.reduce((n, q) => n + q * q, 0);
  const scale = area > 0.45 * r * r ? Math.sqrt((0.45 * r * r) / area) : 1;
  return raw.map((q) => Math.max(5, q * scale));
}

/** Height of the bubble area for `radii` laid out in a strip of width `width` (144 to 420 px). */
export function areaHeight(width: number, radii: number[], gap = 4): number {
  if (width <= 0) return 144;
  const needed = radii.reduce((n, r) => n + Math.PI * (r + gap) ** 2, 0) / 0.45;
  return Math.round(Math.max(144, Math.min(420, needed / width)));
}

/** The circle containing (x, y), the one whose center is relatively closest if several do. */
export function hit<T extends Circle>(circles: readonly T[], x: number, y: number): T | undefined {
  let best: T | undefined;
  let score = Infinity;
  for (const c of circles) {
    if (c.r <= 0) continue;
    const d = Math.hypot(x - c.x, y - c.y) / c.r;
    if (d <= 1 && d < score) [best, score] = [c, d];
  }
  return best;
}

/**
 * Stable identities for the color bubbles of a new palette. `previous` holds the existing bubbles
 * (an id and the shades they grouped); `next` the shades of each new color. Each new color takes the
 * id of the previous bubble it shares the most shades with (largest overlaps first, each id used
 * once); the others get fresh ids from `fresh`.
 */
export function matchGroups(
  previous: readonly { id: number; members: ReadonlySet<number> }[],
  next: readonly (readonly number[])[],
  fresh: () => number,
): number[] {
  const pairs: { overlap: number; g: number; id: number }[] = [];
  next.forEach((members, g) => {
    for (const p of previous) {
      const overlap = members.filter((s) => p.members.has(s)).length;
      if (overlap > 0) pairs.push({ overlap, g, id: p.id });
    }
  });
  pairs.sort((a, b) => b.overlap - a.overlap || a.g - b.g || a.id - b.id);
  const ids: (number | undefined)[] = next.map(() => undefined);
  const used = new Set<number>();
  for (const { g, id } of pairs) {
    if (ids[g] === undefined && !used.has(id)) {
      ids[g] = id;
      used.add(id);
    }
  }
  return ids.map((id) => id ?? fresh());
}
