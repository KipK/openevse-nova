import { describe, expect, it } from 'vitest';
import html from '../index.html?raw';
import tokens from '../src/tokens.css?raw';

// The loading screen and the icon are written in index.html: nothing else keeps their copies in step (m2-nova-icon).
describe('index.html copies', () => {
  it('draws the same N in the tab icon and in the loading screen', () => {
    const paths = [...html.matchAll(/(?:%3Cpath|<path) d=['"]([^'"]+)['"]/g)].map(match => match[1]);
    expect(paths).toHaveLength(2);
    expect(paths[0]).toBe(paths[1]);
  });

  it('uses --bg and --ink of each theme while loading', () => {
    const values = (name: string) => [...tokens.matchAll(new RegExp(`--${name}: (#[0-9a-f]{6});`, 'g'))].map(match => match[1]);
    const rules = [...html.matchAll(/html \{ background: (#[0-9a-f]{6}); color: (#[0-9a-f]{6}); \}/g)];
    expect(rules.map(rule => rule[1])).toEqual(values('bg'));
    expect(rules.map(rule => rule[2])).toEqual(values('ink'));
  });
});
