import { describe, expect, it } from 'vitest';
import { checkContrast, ratio } from '../scripts/contrast.mjs';
import tokens from '../src/tokens.css?raw';
import pairs from '../src/tokens.pairs.json';
import lowContrast from './contrast-fixtures/low-contrast.css.fixture?raw';

describe('token contrast', () => {
  it('computes known ratios', () => {
    expect(ratio('#000000', '#ffffff')).toBeCloseTo(21, 5);
    expect(ratio('#777777', '#ffffff')).toBeCloseTo(4.48, 2);
  });

  // scenario_token_pair_under_aa
  it('fails a fixture pair under AA, naming the theme and the pair', () => {
    const failures = checkContrast(lowContrast, { text: [['ink', 'bg'], ['muted', 'bg']], graphic: [['muted', 'bg']] });
    expect(failures).toHaveLength(3);
    expect(failures[0]).toMatch(/^light: --muted \(#8a9396\) on --bg \(#ffffff\) is [\d.]+:1, needs 4\.5:1/);
    expect(failures.some((f) => f.startsWith('dark: --muted'))).toBe(true);
  });

  it('fails a pair whose token is not defined', () => {
    expect(checkContrast(lowContrast, { text: [['ink', 'nope']] })).toEqual(['light: --ink on --nope: token not defined', 'dark: --ink on --nope: token not defined']);
  });

  it('passes the real tokens in both themes', () => {
    expect(checkContrast(tokens, pairs)).toEqual([]);
  });

  it('declares an ink token for every colour block', () => {
    const declared = new Set(pairs.text.map(([, bg]) => bg));
    for (const block of ['lime', 'blue', 'green', 'amber', 'red']) expect(declared).toContain(block);
  });
});
