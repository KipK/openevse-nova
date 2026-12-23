import { readdirSync } from 'node:fs';
import { relative, resolve, sep } from 'node:path';

// Assign scopes before compilation so parallel transforms and checkout paths cannot affect the output.
export function componentScope() {
  const root = resolve('src');
  const files = readdirSync(root, { recursive: true })
    .filter((file) => file.endsWith('.svelte'))
    .map((file) => file.split(sep).join('/'))
    .sort();
  return ({ filename }) => {
    const index = files.indexOf(relative(root, filename).split(sep).join('/'));
    if (index < 0) throw new Error(`Unknown component scope for ${filename}`);
    return 'nv' + index.toString(36);
  };
}
