// Manual overrides (docs/UI.md §2): the settings that the Detail slider drives, when they were
// set by hand, are kept as the slider moves. The Simple tab counts them and resets them all.
import { DEFAULT_OPTIONS, type Options } from '$lib/engine';

/** The settings that follow the slider when automatic (`null`), and the pixel-art choice. */
export const DRIVEN_KEYS = [
  'minAreaPx',
  'denoise',
  'scale',
  'smoothness',
  'geometry',
  'rounding',
  'pixelMerge',
  'pixelArt',
] as const;
export type DrivenKey = (typeof DRIVEN_KEYS)[number];

/** Whether the setting `key` is set by hand in `o`. */
export function isOverridden(o: Options, key: DrivenKey): boolean {
  switch (key) {
    case 'pixelMerge':
      return o.preprocessing.pixelMerge !== null;
    case 'pixelArt':
      return o.preprocessing.pixelArt !== DEFAULT_OPTIONS.preprocessing.pixelArt;
    default:
      return o[key] !== null;
  }
}

/** The settings set by hand that do not follow the slider. */
export const overrides = (o: Options): DrivenKey[] => DRIVEN_KEYS.filter((k) => isOverridden(o, k));

/** Puts every setting driven by the slider back on automatic. */
export function resetOverrides(o: Options) {
  o.minAreaPx = null;
  o.denoise = null;
  o.scale = null;
  o.smoothness = null;
  o.geometry = null;
  o.rounding = null;
  o.preprocessing.pixelMerge = null;
  o.preprocessing.pixelArt = DEFAULT_OPTIONS.preprocessing.pixelArt;
}
