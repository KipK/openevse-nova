import { describe, expect, it } from 'vitest';
import { texts } from '../src/i18n.svelte';

const holes = (text: string) => (text.match(/\{\w+\}/g) ?? []).sort();

describe('languages', () => {
  it('English and French have the same texts; another language has no text of its own', () => {
    expect(Object.keys(texts.fr!)).toEqual(Object.keys(texts.en!));
    for (const [code, set] of Object.entries(texts)) {
      for (const [key, value] of Object.entries(set)) expect(holes(value), `${code} ${key}`).toEqual(holes(texts.en![key]!));
    }
  });
});
