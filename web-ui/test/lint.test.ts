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
  ['session-storage.ts.fixture', 'src/lib/fixture.ts', 'local-storage'],
  ['session-storage.ts.fixture', PREFS_PATH, 'local-storage'],
  ['session-token-in-local-storage.prefs.fixture', PREFS_PATH, 'local-storage'],
  ['indexeddb.ts.fixture', 'src/lib/fixture.ts', 'storage-api'],
  ['cookie.ts.fixture', 'src/lib/fixture.ts', 'storage-api'],
  // forms the old text scan missed or got wrong
  ['string-hides-comment.ts.fixture', 'src/lib/fixture.ts', 'local-storage'],
  ['bracket-local-storage.ts.fixture', 'src/lib/fixture.ts', 'local-storage'],
  ['bracket-local-storage.ts.fixture', PREFS_PATH, 'local-storage'],
  ['globalthis-local-storage.ts.fixture', 'src/lib/fixture.ts', 'local-storage'],
  ['bracket-cookie.ts.fixture', 'src/lib/fixture.ts', 'storage-api'],
  ['bracket-indexeddb.ts.fixture', 'src/lib/fixture.ts', 'storage-api'],
  ['computed-global.ts.fixture', 'src/lib/fixture.ts', 'global-access'],
  ['computed-globalthis.ts.fixture', 'src/lib/fixture.ts', 'global-access'],
  ['script-bracket.svelte.fixture', 'src/Fixture.svelte', 'local-storage'],
  ['script-computed.svelte.fixture', 'src/Fixture.svelte', 'global-access'],
  // literal text in expressions and component props
  ['literal-text-expression.svelte.fixture', 'src/Fixture.svelte', 'literal-text'],
  ['literal-text-template.svelte.fixture', 'src/Fixture.svelte', 'literal-text'],
  ['literal-text-conditional.svelte.fixture', 'src/Fixture.svelte', 'literal-text'],
  ['literal-text-component.svelte.fixture', 'src/Fixture.svelte', 'literal-text'],
  ['literal-text-component-value.svelte.fixture', 'src/Fixture.svelte', 'literal-text'],
  // colours come from tokens
  ['hex-style-block.svelte.fixture', 'src/Fixture.svelte', 'hex-colour'],
  ['hex-style-attr.svelte.fixture', 'src/Fixture.svelte', 'hex-colour'],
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

  it('passes comments and strings that only mention a banned name', () => {
    expect(lintSource('src/lib/fixture.ts', fixture('comments-and-strings.ts.fixture'))).toEqual([]);
  });

  it('passes a name that every object has, such as toLocaleString', () => {
    const script = "const a = n.toLocaleString(); const b = n['toString']();";
    expect(lintSource('src/lib/fixture.ts', script)).toEqual([]);
    expect(lintSource('src/Fixture.svelte', `<script>${script}</script>`)).toEqual([]);
  });

  it('passes components with key-based text, allowed props, id selectors and token colours', () => {
    expect(lintSource('src/Fixture.svelte', fixture('ok-component.svelte.fixture'))).toEqual([]);
  });

  it('does not allow the computed-global exemption outside prefs, but lets prefs through', () => {
    expect(lintSource(PREFS_PATH, fixture('computed-global.ts.fixture')).map((f) => f.rule)).not.toContain('global-access');
  });

  it('names the branch of a conditional attribute and the line of a string-hidden use', () => {
    expect(lintSource('src/Fixture.svelte', fixture('literal-text-conditional.svelte.fixture'))).toEqual([
      expect.objectContaining({ rule: 'literal-text', message: expect.stringContaining('Stop') }),
      expect.objectContaining({ rule: 'literal-text', message: expect.stringContaining('Start') }),
    ]);
    expect(lintSource('src/lib/fixture.ts', fixture('string-hides-comment.ts.fixture'))).toEqual([expect.objectContaining({ line: 2 })]);
  });

  it('passes the real preferences module', () => {
    expect(lintSource(PREFS_PATH, prefsSource)).toEqual([]);
  });
});
