// Display preferences of the interface, remembered across sessions (docs/UI.md §8).
const TECHNICAL_KEY = 'openvectorizer.technical';

function saved(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null; // storage unavailable (privacy mode, sandbox, tests)
  }
}

let technical = $state(saved(TECHNICAL_KEY) === 'true');

const LENS_KEY = 'openvectorizer.lensSize';
/** Diameter of the Inspect lens on screen (px): default, bounds and step of `[` / `]` [taste]. */
export const LENS = { size: 180, min: 80, max: 400, step: 20 } as const;
const savedLens = Number(saved(LENS_KEY));
let lensSize = $state(
  Number.isFinite(savedLens) && savedLens >= LENS.min && savedLens <= LENS.max ? savedLens : LENS.size,
);

function save(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // The choice simply won't persist.
  }
}

export const prefs = {
  /** "Show technical details": every Technical details fold opens (off by default). */
  get technical(): boolean {
    return technical;
  },
  set technical(on: boolean) {
    technical = on;
    save(TECHNICAL_KEY, String(on));
  },
  /** Diameter of the Inspect lens on screen (px), within `LENS.min`..`LENS.max`. */
  get lensSize(): number {
    return lensSize;
  },
  set lensSize(px: number) {
    lensSize = Math.min(LENS.max, Math.max(LENS.min, px));
    save(LENS_KEY, String(lensSize));
  },
};
