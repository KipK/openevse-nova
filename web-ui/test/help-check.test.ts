// @vitest-environment node
// @ts-nocheck: this check works on real folders, and the project installs no Node types.
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';
import { anchors, checkHelp } from '../scripts/help.mjs';
import { MAX_FILE } from '../src/lib/help';

const link = '[Full guide](../../guide.md#the-section)';
const doc = (body, last = link) => `# Title\n\n${body}\n\n${last}\n`;

describe('the check of docs/help', () => {
  const roots = [];
  afterEach(() => roots.splice(0).forEach(root => rmSync(root, { recursive: true, force: true })));

  const guide = '# Guide\n\n```\n## In code\n```\n\n## The section\n\n## The section\n\n## Réglage : `à` côté (W)\n';
  const good = doc('A **word**.\n\n- one\n- two');
  /** A small repository with topics `alpha` and `beta`; `files` replaces or removes (null) one of them. */
  function check(files = {}) {
    const root = mkdtempSync(join(tmpdir(), 'nova-help-'));
    roots.push(root);
    const all = { 'guide.md': guide, 'help/en/alpha.md': good, 'help/en/beta.md': good, 'help/fr/alpha.md': good, 'help/fr/beta.md': good, ...files };
    for (const [name, content] of Object.entries(all)) {
      if (content === null) continue;
      mkdirSync(dirname(join(root, 'docs', name)), { recursive: true });
      writeFileSync(join(root, 'docs', name), content);
    }
    return checkHelp(root, ['alpha', 'beta']);
  }

  it('accepts a complete folder, and a partial third language', () => {
    expect(check()).toEqual([]);
    expect(check({ 'help/de/beta.md': good })).toEqual([]);
  });

  it('French text missing, English text missing, a file without a topic', () => {
    expect(check({ 'help/fr/beta.md': null })).toEqual(['docs/help/fr/beta.md: missing']);
    expect(check({ 'help/en/alpha.md': null })).toEqual(['docs/help/en/alpha.md: missing']);
    expect(check({ 'help/en/gamma.md': good })).toEqual(['docs/help/en/gamma.md: no "?" button has this topic']);
    expect(check({ 'help/de/gamma.md': good })).toEqual(['docs/help/de/gamma.md: no "?" button has this topic']);
  });

  it('Guide section renamed, guide missing, section only inside a code block', () => {
    expect(check({ 'guide.md': guide.replaceAll('The section', 'Another') })).toContain(
      'docs/help/fr/alpha.md:8: docs/guide.md has no section #the-section');
    expect(check({ 'help/en/beta.md': doc('b', '[g](../../gone.md#x)') })).toEqual(['docs/help/en/beta.md:5: no guide docs/gone.md']);
    expect(check({ 'help/en/beta.md': doc('b', '[g](../../guide.md#in-code)') })).toEqual(
      ['docs/help/en/beta.md:5: docs/guide.md has no section #in-code']);
  });

  it('Translated guide: accents, punctuation and a repeated heading', () => {
    expect(check({ 'help/fr/alpha.md': doc('b', '[g](../../guide.md#réglage--à-côté-w)') })).toEqual([]);
    expect(check({ 'help/fr/alpha.md': doc('b', '[g](../../guide.md#the-section-1)') })).toEqual([]);
    expect(check({ 'help/fr/alpha.md': doc('b', '[g](../../guide.md#the-section-2)') })).toHaveLength(1);
  });

  it.each([
    ['a table', '| a | b |', 3, '"|"'],
    ['a numbered list', 'Steps:\n\n1. first', 5, 'numbered list'],
    ['code', 'Type `6`.', 3, 'code'],
    ['HTML', 'A <b>word</b>.', 3, '"<"'],
    ['a quote', '> said', 3, '">"'],
    ['a second link', 'See [here](other.md).', 3, 'a second link'],
    ['italic with stars', 'A *word* here.', 3, 'italic'],
    ['italic with underscores', 'A _word_ here.', 3, 'italic'],
    ['a list made with *', '* one', 3, 'list made with'],
    ['a list after a sentence', 'Choose:\n- one', 4, 'a list needs an empty line before it'],
    ['a nested list', '- one\n  - two', 4, 'indented list item'],
    ['a second heading', '## More', 3, 'a second heading'],
    ['an unpaired bold', 'One.\n\nA **word.', 5, 'unpaired "**"'],
    ['bold over two items', '- **a\n- b**', 3, 'unpaired "**"'],
    ['a rule', 'One.\n---', 4, '"---"'],
    ['struck text', 'A ~~word~~.', 3, 'struck text'],
    ['an entity', 'A&nbsp;word.', 3, 'HTML entity'],
    ['a bare address', 'See https://example.com today.', 3, 'bare address'],
    ['a backslash escape', 'A \\* star.', 3, 'backslash escape'],
  ])('Format that the window cannot show: %s', (_, body, line, what) => {
    const problems = check({ 'help/en/alpha.md': doc(body) });
    expect(problems.join('\n')).toContain(`docs/help/en/alpha.md:${line}: `);
    expect(problems.join('\n')).toContain(what);
  });

  it('refuses text right under the title, which the window would drop', () => {
    const lost = good.replace('# Title\n\n', '# Title\nLost.\n\n');
    expect(check({ 'help/en/alpha.md': lost })).toEqual(['docs/help/en/alpha.md:2: an empty line must follow the title']);
  });

  it('allows underscores inside a name, a lone one and bold', () => {
    expect(check({ 'help/en/alpha.md': doc('Letters, digits, _ or -, as grid_power_limit and 3 * 25.\n\n**Two\nlines** of bold.') })).toEqual([]);
  });

  it('refuses a long text, CR and a text that is not a help text', () => {
    const long = doc('a'.repeat(MAX_FILE - doc('').length));
    expect(check({ 'help/en/alpha.md': long })).toEqual([]);
    expect(check({ 'help/en/alpha.md': long.replace('a', 'aa') })).toEqual([`docs/help/en/alpha.md:1: ${MAX_FILE + 1} characters, at most ${MAX_FILE}`]);
    expect(check({ 'help/en/alpha.md': good.replaceAll('\n', '\r\n') })).toEqual(['docs/help/en/alpha.md:1: CR line ends']);
    expect(check({ 'help/en/alpha.md': 'Body.\n' }).join('\n')).toContain('the first block must be "# " and a title');
  });

  it('resolves every link that the guides already hold, as GitHub names their sections', () => {
    const docs = fileURLToPath(new URL('../../docs/', import.meta.url));
    let count = 0;
    for (const name of ['en', 'fr'].flatMap(lang => readdirSync(join(docs, lang)).map(file => join(lang, file)))) {
      for (const [, file, section] of readFileSync(join(docs, name), 'utf8').matchAll(/\]\(([\w/-]+\.md)?#([^)\s]+)\)/g)) {
        const target = file ? join(docs, dirname(name), file) : join(docs, name);
        expect(anchors(readFileSync(target, 'utf8')), `${name}: #${section}`).toContain(section);
        count += 1;
      }
    }
    expect(count).toBeGreaterThan(5);
  });
});
