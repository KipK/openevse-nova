// Writes the fixtures as samples (`<Schema>__<case>.json`) into web-ui/.samples for `api/check.sh .samples`.
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { extractFixtures } from './fixtures-lib.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const out = `${root}.samples`;
const { samples } = extractFixtures(readFileSync(`${root}../api/openapi.yaml`, 'utf8'));
rmSync(out, { recursive: true, force: true });
mkdirSync(out);
for (const s of samples) writeFileSync(`${out}/${s.schema}__${s.name}.json`, `${JSON.stringify(s.value, null, 2)}\n`);
console.log(`fixtures: ${samples.length} samples written to web-ui/.samples`);
