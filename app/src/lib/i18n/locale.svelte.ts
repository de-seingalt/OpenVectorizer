// Reactive UI locale. Every `src/lib/locales/*.json` file is bundled at build time (works offline):
// adding a language means adding a file there, named after its BCP 47 tag (`de.json`, `pt-BR.json`).
import { negotiate, translate, type Catalog, type MessageKey, type Params } from './translate';

const files = import.meta.glob<Catalog>('../locales/*.json', { eager: true, import: 'default' });

/** Catalogs by locale code (the file name without `.json`). */
export const catalogs: Record<string, Catalog> = Object.fromEntries(
  Object.entries(files).map(([path, catalog]) => [path.replace(/^.*\/|\.json$/g, ''), catalog]),
);

function displayName(catalog: Catalog, code: string): string {
  const meta = catalog._meta;
  const name = typeof meta === 'object' ? (meta as Catalog).name : undefined;
  return typeof name === 'string' ? name : code;
}

/** Available locales, each with its name in its own language, sorted by that name. */
export const locales: { code: string; name: string }[] = Object.entries(catalogs)
  .map(([code, catalog]) => ({ code, name: displayName(catalog, code) }))
  .sort((a, b) => a.name.localeCompare(b.name));

const STORAGE_KEY = 'openvectorizer.locale';

function savedLocale(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null; // storage unavailable (privacy mode, sandbox, tests)
  }
}

function browserLocales(): readonly string[] {
  if (typeof navigator === 'undefined') return [];
  return navigator.languages?.length ? navigator.languages : [navigator.language];
}

let current = $state(negotiate(Object.keys(catalogs), savedLocale(), browserLocales()));

function applyToDocument() {
  if (typeof document !== 'undefined') document.documentElement.lang = current;
}
applyToDocument();

/** The current locale code (reactive). */
export const i18n = {
  get locale(): string {
    return current;
  },
};

/** Switches the UI language and remembers the choice. */
export function setLocale(code: string) {
  if (!(code in catalogs)) return;
  current = code;
  applyToDocument();
  try {
    localStorage.setItem(STORAGE_KEY, code);
  } catch {
    // The choice simply won't persist.
  }
}

/** The message `key` in the current locale (reactive), with `{name}` placeholders filled from `params`. */
export function t(key: MessageKey, params?: Params): string {
  return translate(catalogs, current, key, params);
}

/** A ratio (0.5) as a percentage in the current locale's style ("50%", "50 %"). */
export function percent(ratio: number): string {
  return new Intl.NumberFormat(current, { style: 'percent', maximumFractionDigits: 0 }).format(ratio);
}

/** A number in the current locale's style, with a fixed number of decimals. */
export function decimal(value: number, digits = 1): string {
  return new Intl.NumberFormat(current, { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(value);
}
