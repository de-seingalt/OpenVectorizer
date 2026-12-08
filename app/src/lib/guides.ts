// Guides (straight lines, tangent arcs, circles, ellipses, symmetries found by the engine).
// The user turns followed guides off (`options.disabledGuides`) and forces candidates on
// (`options.forcedGuides`); both lists hold the kind and position, found again at every tracing.
import type { Guide, GuideKey, ItemKind, Options } from '$lib/engine';

/** Must match `GUIDE_REACH` in crates/core/src/guide.rs. */
const REACH = 2;

const key = (g: Guide): GuideKey => ({ kind: g.kind, x: g.x, y: g.y });
const other = (g: Guide) => (k: GuideKey) => k.kind !== g.kind || Math.hypot(k.x - g.x, k.y - g.y) > REACH;

/** Click on a guide: followed → off → followed; candidate → forced → candidate. */
export function toggleGuide(options: Options, g: Guide) {
  switch (g.status) {
    case 'followed':
      options.disabledGuides = [...options.disabledGuides, key(g)];
      break;
    case 'off':
      options.disabledGuides = options.disabledGuides.filter(other(g));
      break;
    case 'candidate':
      options.forcedGuides = [...options.forcedGuides, key(g)];
      break;
    case 'forced':
      options.forcedGuides = options.forcedGuides.filter(other(g));
      break;
  }
}

/** Color of each kind of guide (and of the base shapes of step 1) over the image. */
export const GUIDE_COLORS: Record<Guide['kind'], string> = {
  line: '#0891b2',
  arc: '#c026d3',
  circle: '#ea580c',
  ellipse: '#ea580c',
  symmetry: '#7c3aed',
  repeat: '#16a34a',
  align: '#0284c7',
  segment: '#0d9488',
  junction: '#db2777',
  blob: '#ca8a04',
  stroke: '#9333ea',
};

/** Color of each kind of guide of the Guide detection tab (docs/UI.md §3.2). */
export const ITEM_COLORS: Record<ItemKind, string> = {
  chain: '#facc15',
  segment: GUIDE_COLORS.segment,
  arc: GUIDE_COLORS.arc,
  circle: GUIDE_COLORS.circle,
  ellipse: GUIDE_COLORS.ellipse,
  stroke: '#22c55e',
  spot: '#84cc16',
  gridLine: '#f43f5e',
};
