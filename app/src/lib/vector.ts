// The sections of the Expert mode's vector tabs (docs/UI.md §9): what the tracing made of the
// palette and the guides, display first, each with its one view on the result.
import type { GuideKind } from '$lib/engine';
import type { VectorTab } from '$lib/filters';

export type VectorSection =
  'palette' | 'boundaries' | 'geometry' | 'smallest' | 'repair' | 'seams' | 'corners' | 'regularity';

/** The view of a vector section: a map of the analysis, or the result with some of its marks. */
export type VectorView = { layer: 'status' } | { guides: readonly GuideKind[]; corners: boolean };

export const VECTOR_SECTIONS: Record<VectorTab, readonly VectorSection[]> = {
  palette: ['palette'],
  tracing: ['boundaries', 'geometry'],
  regions: ['smallest', 'repair', 'seams'],
  finishing: ['corners', 'regularity'],
};

/** The guides of the tracing drawn by the geometry section, and by the repair and regularity ones. */
export const GEOMETRY_KINDS: readonly GuideKind[] = ['line', 'arc', 'circle', 'ellipse', 'segment', 'junction'];
export const REPAIR_KINDS: readonly GuideKind[] = ['stroke', 'blob'];
export const REGULARITY_KINDS: readonly GuideKind[] = ['symmetry', 'repeat', 'align'];

/** The one view of a vector section (none open: the result alone). */
export function vectorView(section: VectorSection | null): VectorView {
  switch (section) {
    case 'boundaries':
      return { layer: 'status' };
    case 'geometry':
      return { guides: GEOMETRY_KINDS, corners: false };
    case 'repair':
      return { guides: REPAIR_KINDS, corners: false };
    case 'regularity':
      return { guides: REGULARITY_KINDS, corners: false };
    case 'corners':
      return { guides: [], corners: true };
    default:
      return { guides: [], corners: false };
  }
}
