import { describe, expect, it } from 'vitest';
import { catalogs, locales, setLocale, t } from './locale.svelte';
import { format, lookup, messageKeys, negotiate, translate, type Catalog } from './translate';

const reference = catalogs.en!;
const referenceKeys = new Set(messageKeys(reference));

describe('locale files', () => {
  it('include the English reference locale', () => {
    expect(referenceKeys.size).toBeGreaterThan(50);
    expect(locales.map((l) => l.code)).toContain('en');
  });

  for (const [code, catalog] of Object.entries(catalogs)) {
    it(`${code}.json has a display name and only keys that exist in en.json`, () => {
      expect(locales.find((l) => l.code === code)?.name).not.toBe(code);
      const unknown = messageKeys(catalog).filter((key) => !referenceKeys.has(key));
      expect(unknown, `keys of ${code}.json missing from en.json`).toEqual([]);
    });

    it(`${code}.json uses the same placeholders as en.json`, () => {
      // `{count}` may be left out of a plural form (e.g. "one" spelt as a word).
      const placeholders = (c: Catalog, key: string) =>
        [...new Set(JSON.stringify(lookup(c, key)).match(/\{\w+\}/g))]
          .filter((p) => p !== '{count}')
          .sort()
          .join();
      const differing = messageKeys(catalog).filter(
        (key) => referenceKeys.has(key) && placeholders(catalog, key) !== placeholders(reference, key),
      );
      expect(differing).toEqual([]);
    });
  }

  it('reports the keys each locale has yet to translate', () => {
    // Not a failure: missing keys fall back to English. Listed for translators.
    for (const [code, catalog] of Object.entries(catalogs)) {
      const present = new Set(messageKeys(catalog));
      const missing = [...referenceKeys].filter((key) => !present.has(key));
      if (missing.length) console.info(`${code}.json: ${missing.length} untranslated key(s): ${missing.join(', ')}`);
    }
  });
});

describe('translate', () => {
  const test: Record<string, Catalog> = {
    en: { a: { hello: 'Hello {name}', only: 'English only' }, n: { one: '{count} file', other: '{count} files' } },
    fr: { a: { hello: 'Bonjour {name}' }, n: { one: '{count} fichier', other: '{count} fichiers' } },
  };

  it('interpolates parameters', () => {
    expect(translate(test, 'fr', 'a.hello', { name: 'Ada' })).toBe('Bonjour Ada');
  });

  it('falls back to English for a missing key, then to the key itself', () => {
    expect(translate(test, 'fr', 'a.only')).toBe('English only');
    expect(translate(test, 'de', 'a.hello', { name: 'Ada' })).toBe('Hello Ada');
    expect(translate(test, 'fr', 'a.nothing')).toBe('a.nothing');
  });

  it('selects plural forms with the rules of the locale', () => {
    expect(translate(test, 'en', 'n', { count: 0 })).toBe('0 files');
    expect(translate(test, 'en', 'n', { count: 1 })).toBe('1 file');
    expect(translate(test, 'fr', 'n', { count: 0 })).toBe('0 fichier');
    expect(translate(test, 'fr', 'n', { count: 2 })).toBe('2 fichiers');
  });

  it('leaves unknown placeholders visible', () => {
    expect(format('en', 'Hi {who}', {})).toBe('Hi {who}');
  });
});

describe('negotiate', () => {
  const available = ['en', 'fr', 'pt-BR'];
  it('prefers the saved choice', () => {
    expect(negotiate(available, 'fr', ['en-US'])).toBe('fr');
  });
  it('ignores a saved choice that no longer exists', () => {
    expect(negotiate(available, 'xx', ['fr-CA'])).toBe('fr');
  });
  it('matches browser languages exactly, then on the primary subtag', () => {
    expect(negotiate(available, null, ['de-DE', 'fr-BE', 'en'])).toBe('fr');
    expect(negotiate(available, null, ['pt-PT'])).toBe('pt-BR');
    expect(negotiate(available, null, ['PT-br'])).toBe('pt-BR');
  });
  it('defaults to English', () => {
    expect(negotiate(available, null, ['de', 'ja'])).toBe('en');
    expect(negotiate(available, null, [])).toBe('en');
  });
});

describe('t', () => {
  it('follows the current locale', () => {
    setLocale('fr');
    expect(t('app.open')).toBe('Ouvrir');
    expect(t('corners.sharpOfTotal', { count: 3, total: 8 })).toBe('3 vifs sur 8');
    setLocale('en');
    expect(t('app.open')).toBe('Open');
    expect(t('app.shapes', { count: 1 })).toBe('1 shape');
  });

  it('only accepts keys of en.json', () => {
    // @ts-expect-error: a misspelt key fails `pnpm check`.
    expect(t('app.opne')).toBe('app.opne');
  });
});
