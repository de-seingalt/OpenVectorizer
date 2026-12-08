// Pure i18n helpers: message lookup, plurals, interpolation and locale negotiation.
// The reactive current locale lives in `locale.svelte.ts`.
import type en from '../locales/en.json';

/** Plural forms of a message, by CLDR category (`Intl.PluralRules`); `other` is required. */
export type PluralForms = Partial<Record<Intl.LDMLPluralRule, string>> & { other: string };

/** A locale file: nested groups of messages (plain strings or plural forms). */
export interface Catalog {
  [key: string]: string | PluralForms | Catalog;
}

/** Dotted paths to the messages of a catalog (a plural object is one message). */
type Paths<T> = {
  [K in keyof T & string]: T[K] extends string ? K : T[K] extends { other: string } ? K : `${K}.${Paths<T[K]>}`;
}[keyof T & string];

/** Every message key, typed from the reference locale (en.json). */
export type MessageKey = Exclude<Paths<typeof en>, `_meta.${string}`>;

/** Values interpolated into `{name}` placeholders; `count` also selects the plural form. */
export type Params = Record<string, string | number>;

export const REFERENCE_LOCALE = 'en';

function isPlural(value: unknown): value is PluralForms {
  return typeof value === 'object' && value !== null && typeof (value as PluralForms).other === 'string';
}

/** The message at a dotted key, or undefined if the catalog lacks it. */
export function lookup(catalog: Catalog | undefined, key: string): string | PluralForms | undefined {
  let node: unknown = catalog;
  for (const part of key.split('.')) {
    if (typeof node !== 'object' || node === null) return undefined;
    node = (node as Record<string, unknown>)[part];
  }
  return typeof node === 'string' || isPlural(node) ? node : undefined;
}

/** Picks the plural form (from `params.count`) and fills the `{name}` placeholders. */
export function format(locale: string, message: string | PluralForms, params?: Params): string {
  let text: string;
  if (typeof message === 'string') text = message;
  else {
    const category = new Intl.PluralRules(locale).select(Number(params?.count ?? 0));
    text = message[category] ?? message.other;
  }
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (match, name: string) => (name in params ? String(params[name]) : match));
}

/**
 * Translates `key` in `locale`, falling back to the reference locale, then to the key itself
 * (so that a missing string is visible rather than blank).
 */
export function translate(catalogs: Record<string, Catalog>, locale: string, key: string, params?: Params): string {
  for (const code of [locale, REFERENCE_LOCALE]) {
    const message = lookup(catalogs[code], key);
    if (message !== undefined) return format(code, message, params);
  }
  return key;
}

/** All message keys of a catalog, as dotted paths (excluding `_meta`). */
export function messageKeys(catalog: Catalog, prefix = ''): string[] {
  return Object.entries(catalog).flatMap(([name, value]) => {
    if (!prefix && name === '_meta') return [];
    const key = prefix + name;
    return typeof value === 'string' || isPlural(value) ? [key] : messageKeys(value, `${key}.`);
  });
}

/**
 * Chooses the UI locale: the saved choice if still available, else the first of the browser's
 * preferred languages that matches (exactly, then on the primary subtag), else the reference locale.
 */
export function negotiate(available: readonly string[], saved: string | null, preferred: readonly string[]): string {
  const lower = (s: string) => s.toLowerCase();
  const exact = (tag: string) => available.find((code) => lower(code) === lower(tag));
  if (saved) {
    const match = exact(saved);
    if (match) return match;
  }
  for (const tag of preferred) {
    const primary = lower(tag.split('-')[0] ?? '');
    const match = exact(tag) ?? exact(primary) ?? available.find((code) => lower(code.split('-')[0] ?? '') === primary);
    if (match) return match;
  }
  return REFERENCE_LOCALE;
}
