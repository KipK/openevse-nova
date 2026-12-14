import { describe, expect, it } from 'vitest';
import { lintSource, PREFS_PATH } from '../scripts/lint.mjs';
import prefsSource from '../src/lib/prefs.ts?raw';

const fixtures = import.meta.glob<string>('./lint-fixtures/*.fixture', { query: '?raw', import: 'default', eager: true });
const fixture = (name: string): string => {
  const text = fixtures[`./lint-fixtures/${name}`];
  if (text === undefined) throw new Error(`missing fixture ${name}`);
  return text;
};

// Each fixture breaks exactly one lint and must fail it; the clean ones must pass.
const failing: [file: string, path: string, rule: string][] = [
  ['literal-text-node.svelte.fixture', 'src/Fixture.svelte', 'literal-text'],
  ['literal-text-attr.svelte.fixture', 'src/Fixture.svelte', 'literal-text'],
  ['literal-text-title.svelte.fixture', 'src/Fixture.svelte', 'literal-text'],
  ['html-tag.svelte.fixture', 'src/Fixture.svelte', 'html-tag'],
  ['inner-html.ts.fixture', 'src/lib/fixture.ts', 'html-tag'],
  ['local-storage-outside.ts.fixture', 'src/lib/fixture.ts', 'local-storage'],
  ['local-storage-key.prefs.fixture', PREFS_PATH, 'local-storage'],
  ['local-storage-variable-key.prefs.fixture', PREFS_PATH, 'local-storage'],
  ['session-storage.ts.fixture', 'src/lib/fixture.ts', 'storage-api'],
  ['indexeddb.ts.fixture', 'src/lib/fixture.ts', 'storage-api'],
  ['cookie.ts.fixture', 'src/lib/fixture.ts', 'storage-api'],
];

describe('lints', () => {
  it.each(failing)('%s fails its lint', (file, path, rule) => {
    expect(lintSource(path, fixture(file)).map((f) => f.rule)).toContain(rule);
  });

  // scenario_literal_text_in_a_component
  it('reports the literal text with its line', () => {
    const found = lintSource('src/Fixture.svelte', fixture('literal-text-node.svelte.fixture'));
    expect(found).toEqual([expect.objectContaining({ rule: 'literal-text', line: 6 })]);
  });

  it('passes a component that uses keys, symbols and numbers only', () => {
    expect(lintSource('src/Fixture.svelte', fixture('ok.svelte.fixture'))).toEqual([]);
  });

  it('passes the real preferences module', () => {
    expect(lintSource(PREFS_PATH, prefsSource)).toEqual([]);
  });
});
