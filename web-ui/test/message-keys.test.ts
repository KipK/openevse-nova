import { describe, expect, it } from 'vitest';
import { parseAst } from 'vite';
import { shortenKeys } from '../scripts/message-keys.mjs';

const keys = ['limit.max', 'backup.title', 'warning.clock', 'warning.none', 'scan.found.one', 'scan.found.other', 'limit.max_hint', 'charge.on'];
const run = (code: string) => shortenKeys(code, parseAst(code), keys);

describe('short message keys', () => {
  it('renames a key in the table and in its uses alike', () => {
    expect(run('const en={"backup.title":"Backup"};t(`backup.title`);const page={name:"backup.title"}'))
      .toBe('const en={"~0":"Backup"};t("~0");const page={name:"~0"}');
  });

  it.each([
    ['a sum', 'const en={"warning.clock":1,"warning.none":2};t("warning."+code);t("warning.none")'],
    ['a longer sum', 'const en={"charge.on":1};t("charge."+state+suffix)'],
    ['a template', 'const en={"warning.clock":1};t(`warning.${code}`)'],
    ['a prefix kept apart', 'const en={"warning.clock":1};const prefix="warning.";t(prefix.concat(code))'],
    ['an ending', 'const en={"limit.max_hint":1};t(name+"_hint")'],
    ['an ending in a template', 'const en={"limit.max_hint":1};t(`${name}_hint`)'],
    ['the middle of a name', 'const en={"charge.on":1};t(`charge.${state}`)'],
    ['a name with an optional ending', 'const en={"charge.on":1,"charge.on_hint":2};t(`charge.on${more?"_hint":""}`)'],
    ['a whole name', 'const en={"limit.max":1,"limit.max_hint":2};const key="limit.max";t(key);t(`${key}_hint`)'],
    ['a plural', 'const en={"scan.found.one":1,"scan.found.other":2};t("scan.found",{count})'],
  ])('keeps a key built from %s', (_, code) => {
    expect(run(code)).toBe(code);
  });

  it('is not stopped by a text that is only compared', () => {
    expect(run('const en={"charge.on":1};if(state==="on")t("charge.on")')).toBe('const en={"~0":1};if(state==="on")t("~0")');
  });

  it('leaves other texts, longer ones and names alone', () => {
    const code = 'const html=`<p id="backup.title">`;t("other.key");x.backup.title';
    expect(run(code)).toBe(code);
  });

  it('keeps the order of the table', () => {
    const many = Array.from({ length: 50 }, (_, index) => `page.text${String.fromCharCode(97 + index % 26)}${index}x`);
    const code = `const en={${many.map((key, index) => `"${key}":${index}`)}};`;
    const table = new Function(shortenKeys(code, parseAst(code), many) + 'return en')();
    expect(Object.values(table)).toEqual(many.map((_, index) => index));
    expect(Object.keys(table)).not.toContain(many[0]);
  });
});
