// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { guideUrl, helpRef, parseHelp } from '../src/lib/help';

const link = '[Full guide](../../guide.md#the-section)';
const doc = (body: string, last = link) => `# Title\n\n${body}\n\n${last}\n`;

describe('the format of a help text', () => {
  it('gives paragraphs, lists, bold and the guide link', () => {
    expect(parseHelp(doc('The **whole house**, car\nincluded.\n\n- one **bold**\n- two\n  lines'))).toEqual({
      blocks: [
        { list: false, items: [['The ', 'whole house', ', car\nincluded.']] },
        { list: true, items: [['one ', 'bold', ''], ['two\n  lines']] },
      ],
      link: { text: 'Full guide', path: 'guide.md#the-section' },
    });
  });

  it.each([
    ['another site', '[g](https://example.com/a.md#b)'],
    ['another site behind docs', '[g](../../https://example.com/a.md#b)'],
    ['a script address', '[g](javascript:alert(1))'],
    ['a protocol-relative address', '[g](//example.com/a.md#b)'],
    ['a climb', '[g](../../../README.md#b)'],
    ['a climb after a folder', '[g](../../a/../../b.md#c)'],
    ['an encoded climb', '[g](../../%2e%2e/b.md#c)'],
    ['no section', '[g](../../a.md)'],
    ['text after the link', `${link} and more`],
    ['no link', 'Just text.'],
  ])('refuses %s as the guide link', (_, last) => {
    expect(parseHelp(doc('Body.', last))).toBeNull();
  });

  it.each([
    ['HTML', '<!DOCTYPE html>\n<html><body>Sign in</body></html>'],
    ['an empty text', ''],
    ['a title alone', '# Title\n'],
    ['no title', `Body.\n\n${link}\n`],
    ['text right under the title', doc('Body.').replace('# Title\n\n', '# Title\nLost.\n\n')],
    ['CR line ends', doc('Body.').replaceAll('\n', '\r\n')],
    ['a truncated file', doc('Body.').slice(0, -10)],
  ])('refuses %s', (_, source) => {
    expect(parseHelp(source)).toBeNull();
  });

  it('accepts an accented section of a translated guide', () => {
    expect(parseHelp(doc('Corps.', '[Guide](../../fr/délestage.md#x)'))).toBeNull(); // the file name stays plain
    expect(parseHelp(doc('Corps.', '[Guide](../../delestage.md#réglage-à-côté)'))!.link.path).toBe('delestage.md#réglage-à-côté');
  });

  it('never throws on random text, and a link it accepts stays under docs/', () => {
    const parts = ['# ', 'T', '\n', '\n\n', '- ', '**', 'é', ' ', '[', ']', '(', ')', '](', '../../', '../', '..', '/', '.md#', '%2e',
      'https:', 'javascript:', '\\', '?', '#', '<', '\r', 'a'];
    let seed = 1;
    const random = (n: number) => { seed = (seed * 48271) % 2147483647; return seed % n; };
    const soup = () => Array.from({ length: random(12) }, () => parts[random(parts.length)]).join('');
    let accepted = 0;
    for (let i = 0; i < 20000; i += 1) {
      // Half are only noise; half are a real text with a noisy link or body.
      const source = i % 4 === 0 ? soup() : i % 4 === 1 ? doc(soup()) : doc('b', `[l](../../${soup()}.md#${soup()}a)`);
      const help = parseHelp(source);
      if (!help) continue;
      accepted += 1;
      const url = new URL(guideUrl('main', help.link.path)).href;
      expect(url.startsWith('https://github.com/KipK/openevse-nova/blob/main/docs/'), JSON.stringify(source)).toBe(true);
    }
    expect(accepted).toBeGreaterThan(500);
  });

  it.each([
    ['v0.1.0', 'v0.1.0'], ['v10.20.30', 'v10.20.30'], ['v0.1.0-beta.2', 'v0.1.0-beta.2'], ['v0.1.0-beta.2-dirty', 'main'], ['1a2b3c4', 'main'], ['1a2b3c4-dirty', 'main'],
    ['v0.1.0-dirty', 'main'], ['v0.1.0-3-g1a2b3c4', 'main'], ['v1', 'main'], [undefined, 'main'],
  ])('reads the help of build %s at %s', (build, ref) => {
    expect(helpRef(build)).toBe(ref);
  });
});
