// @vitest-environment node
// @ts-nocheck: runs git on real folders, and the project installs no Node types.
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

// scripts/locales.mjs runs on a copy in a repository of its own, with a few texts.
const en = {
  'a.title': 'Title', 'a.amps': '{value} A', 'a.days.one': '{count} day', 'a.days.other': '{count} days',
  'lcd.ready': 'Ready', 'lcd.full': 'Charged',
};
let root: string;

const env = { ...process.env, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_SYSTEM: '/dev/null' };
const git = (...args: string[]) =>
  execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', ...args], { cwd: root, env, stdio: 'pipe' });
const write = (file: string, value: unknown) => writeFileSync(join(root, 'web-ui', file), JSON.stringify(value));
const commit = (texts: object) => {
  write('src/locales/en.json', texts);
  git('add', '-A');
  git('commit', '-qm', 'texts', '--allow-empty');
};
function run(args: string[] = ['fr'], at = root) {
  const done = spawnSync('node', [join(at, 'web-ui/scripts/locales.mjs'), ...args], { env, encoding: 'utf8' });
  return { status: done.status, out: done.stdout + done.stderr };
}

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'locales-'));
  mkdirSync(join(root, 'web-ui/scripts'), { recursive: true });
  mkdirSync(join(root, 'web-ui/src/locales'), { recursive: true });
  copyFileSync(resolve('scripts/locales.mjs'), join(root, 'web-ui/scripts/locales.mjs'));
  write('scripts/reworded.json', {});
  git('init', '-q');
  commit(en);
});
afterEach(() => rmSync(root, { recursive: true, force: true }));

describe('the texts of a language', () => {
  it.each<[string, string, Record<string, unknown>, string]>([
    ['an unknown key', 'fr', { 'a.nope': 'x' }, 'a.nope: unknown key'],
    ['an empty text', 'fr', { 'a.title': ' ' }, 'a.title: empty'],
    ['a text that is not a string', 'fr', { 'a.title': 3 }, 'a.title: empty'],
    ['other placeholders', 'fr', { 'a.amps': '{valeur} A' }, 'a.amps: placeholders'],
    ['HTML', 'fr', { 'a.title': '<b>Titre</b>' }, 'a.title: HTML'],
    ['an accent on the screen', 'fr', { 'lcd.full': 'Chargé' }, 'lcd.full: not plain ASCII'],
    ['a screen line too long', 'fr', { 'lcd.full': 'x'.repeat(17) }, 'lcd.full: 17 characters, 16 at most'],
    ['a screen word too long for its figure', 'fr', { 'lcd.ready': 'x'.repeat(12) }, '12 characters, 11 at most'],
    ['screen words in a language the screen cannot show', 'ja', { 'lcd.full': 'x' }, 'lcd.full: unknown key'],
  ])('fails on %s', (_, code, texts, problem) => {
    write(`src/locales/${code}.json`, texts);
    const { status, out } = run([code]);
    expect(out).toContain(problem);
    expect(status).toBe(1);
  });

  it('only counts a missing text, and refuses it with --complete', () => {
    write('src/locales/cs.json', { 'a.title': 'Nadpis' });
    // Czech: days.one, days.few and days.other, then amps and the two screen words.
    expect(run(['cs'])).toEqual({ status: 0, out: expect.stringContaining('cs: 1 texts, 6 missing') });
    const { status, out } = run(['--complete', 'cs']);
    expect(out).toContain('a.days.few: missing');
    expect(status).toBe(1);
    expect(run(['de']).status).toBe(0); // no file
    expect(run(['--complete', 'de']).status).toBe(1);
  });

  it('measures the pack without the screen words, and bounds it', () => {
    write('src/locales/fr.json', { 'a.title': 'Titre' });
    const size = () => /(\d+) B compressed/.exec(run().out)![1];
    const alone = size();
    write('src/locales/fr.json', { 'a.title': 'Titre', 'lcd.full': 'Charge finie' });
    expect(size()).toBe(alone);
    // A text that gzip cannot shrink much.
    let seed = 1;
    const noise = Array.from({ length: 60_000 }, () => String.fromCharCode(65 + ((seed = (seed * 48271) % 2147483647) % 60)));
    write('src/locales/fr.json', { 'a.title': noise.join('').replaceAll('<', '.') });
    expect(run()).toEqual({ status: 1, out: expect.stringContaining('28608 at most') });
  });
});

describe('a text that changed under the same key', () => {
  const changed = { ...en, 'a.title': 'Heading' };

  it('is not looked for before the first version: development tags are none', () => {
    git('tag', 'development');
    git('tag', 'abc1234');
    git('tag', 'v1.0.0-rc1');
    commit(changed);
    expect(run().status).toBe(0);
  });

  it('fails unless reworded.json holds the new text', () => {
    git('tag', 'v1.0.0-beta.1');
    commit({ ...changed, 'a.new': 'New' });
    expect(run()).toEqual({ status: 1, out: expect.stringContaining('a.title: changed since v1.0.0-beta.1') });
    write('scripts/reworded.json', { 'a.title': 'Heading' });
    expect(run().status).toBe(0);
    commit({ ...en, 'a.title': 'Name' });
    expect(run().status).toBe(1);
  });

  it('compares with the highest version: by number, a beta below its version', () => {
    const tagged = (tag: string, title: string) => {
      commit({ ...en, 'a.title': title });
      git('tag', tag);
    };
    tagged('v1.9.0', 'one');
    tagged('v1.10.0-beta.2', 'two');
    expect(run().out).not.toContain('changed since');
    tagged('v1.10.0-beta.10', 'three');
    tagged('v1.10.0', 'four');
    tagged('v1.2.0', 'five'); // the newest tag, not the highest
    expect(run().out).toContain('changed since v1.10.0.');
  });

  it('fails on a shallow checkout', () => {
    commit(en);
    const shallow = join(root, 'shallow');
    git('clone', '-q', '--depth', '1', `file://${root}`, shallow);
    expect(run(['fr'], shallow)).toEqual({ status: 1, out: expect.stringContaining('shallow checkout') });
  });
});
