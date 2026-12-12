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

export const prefs = {
  /** "Show technical details": every Technical details fold opens (off by default). */
  get technical(): boolean {
    return technical;
  },
  set technical(on: boolean) {
    technical = on;
    try {
      localStorage.setItem(TECHNICAL_KEY, String(on));
    } catch {
      // The choice simply won't persist.
    }
  },
};
