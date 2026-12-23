// Check of the help texts in docs/help/ (change m2-online-help, design D9). Plain Node, no package: the topic list
// and the parser are the UI's own, so the check and the window cannot disagree.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { MAX_FILE, parseHelp, topics } from '../src/lib/help.ts';

/** The anchor GitHub gives a heading. */
const slug = (heading) => heading
  .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
  .toLowerCase()
  .replace(/[^\p{L}\p{M}\p{N}\p{Pc} -]/gu, '')
  .replace(/ /g, '-');

/** Every anchor of a Markdown file, code blocks skipped; a repeated heading gets `-1`, `-2`... */
export function anchors(markdown) {
  const found = new Set();
  let fence = '';
  for (const line of markdown.split(/\r?\n/)) {
    const mark = /^ {0,3}(`{3,}|~{3,})/.exec(line)?.[1];
    if (mark) {
      if (!fence) fence = mark;
      else if (mark.startsWith(fence)) fence = '';
      continue;
    }
    const heading = !fence && /^ {0,3}#{1,6}\s+(.*?)(?:\s+#+)?\s*$/.exec(line)?.[1];
    if (!heading && heading !== '') continue;
    const base = slug(heading);
    let anchor = base;
    for (let n = 1; found.has(anchor); n += 1) anchor = `${base}-${n}`;
    found.add(anchor);
  }
  return found;
}

// What GitHub would format and the window would show raw.
const RAW = [
  [/</, '"<" (HTML is not shown)'],
  [/`/, 'code'],
  [/\|/, '"|" (a table is not shown)'],
  [/---/, '"---" (a rule or a heading)'],
  [/~~/, 'struck text'],
  [/&#?\w+;/, 'HTML entity'],
  [/https?:\/\//, 'bare address'],
  [/\\(?![\p{L}\p{N} ])/u, 'backslash escape'],
  [/>/, '">" (HTML and quotes are not shown)'],
  [/^\s*\d+[.)]\s/, 'numbered list'],
  [/^\s*[*+]\s/, 'list made with "*" or "+": use "- "'],
  [/^\s+-\s/, 'indented list item'],
  [/\*(?![\s*])[^*]*?(?<![\s*])\*/, 'italic'],
  [/(?<![\p{L}\p{N}_])_(?![\s_])[^_]*?(?<![\s_])_(?![\p{L}\p{N}_])/u, 'italic'],
];

/** The problems of one text, each as `[line, message]`. The guide link is checked against `docs`. */
function textProblems(source, docs) {
  const found = [];
  if (source.includes('\r')) return [[1, 'CR line ends']];
  if (source.length > MAX_FILE) found.push([1, `${source.length} characters, at most ${MAX_FILE}`]);
  const lines = source.trimEnd().split('\n');
  const last = lines.length;
  let block = 0; // line of the first line of the current block
  let list = false;
  const items = []; // cut as the window cuts them: bold never runs from one into the next
  lines.forEach((line, i) => {
    const at = i + 1;
    if (!line) { block = 0; return; }
    if (at === 2) found.push([at, 'an empty line must follow the title']);
    if (!block || (list && line.startsWith('- '))) items.push({ at, text: line });
    else items.at(-1).text += `\n${line}`;
    if (!block) { block = at; list = line.startsWith('- '); }
    else if (!list && line.startsWith('- ')) found.push([at, 'a list needs an empty line before it']);
    if (at > 1 && /^\s*#/.test(line)) found.push([at, 'a second heading']);
    if (at < last && /\]\(|\]\[/.test(line)) found.push([at, 'a second link']);
    // The link itself is the parser's to judge.
    if (at === last) return;
    const rest = line.replace(/\*\*[^*]+\*\*/g, 'x');
    for (const [pattern, what] of RAW) if (pattern.test(rest)) found.push([at, what]);
  });
  // Bold may run over a line end.
  for (const { at, text } of items) {
    if (text.replace(/\*\*[^*]+\*\*/g, '').includes('**')) found.push([at, 'unpaired "**"']);
  }
  const parsed = parseHelp(source);
  if (!parsed) {
    if (!lines[0].startsWith('# ')) found.push([1, 'the first block must be "# " and a title']);
    else if (!lines[1]) found.push([last, 'the last block must be one link: [text](../../<guide>.md#<section>)']);
    return found;
  }
  const [file, section] = parsed.link.path.split('#');
  const guide = join(docs, file);
  if (!existsSync(guide)) found.push([last, `no guide docs/${file}`]);
  else if (!anchors(readFileSync(guide, 'utf8')).has(section)) found.push([last, `docs/${file} has no section #${section}`]);
  return found;
}

/** @returns {string[]} the problems of the help texts of the repository at `root`. */
export function checkHelp(root, names = topics) {
  const docs = join(root, 'docs');
  const help = join(docs, 'help');
  const present = existsSync(help)
    ? readdirSync(help, { withFileTypes: true }).filter(entry => entry.isDirectory()).map(entry => entry.name)
    : [];
  const problems = [];
  for (const lang of new Set(['en', 'fr', ...present])) {
    const files = present.includes(lang) ? readdirSync(join(help, lang)).sort() : [];
    if (lang === 'en' || lang === 'fr') {
      for (const topic of names) {
        if (!files.includes(`${topic}.md`)) problems.push(`docs/help/${lang}/${topic}.md: missing`);
      }
    }
    for (const file of files) {
      const path = `docs/help/${lang}/${file}`;
      if (!names.some(topic => file === `${topic}.md`)) problems.push(`${path}: no "?" button has this topic`);
      else for (const [line, message] of textProblems(readFileSync(join(help, lang, file), 'utf8'), docs)) {
        problems.push(`${path}:${line}: ${message}`);
      }
    }
  }
  return problems;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const problems = checkHelp(fileURLToPath(new URL('../..', import.meta.url)));
  for (const problem of problems) console.error(problem);
  if (problems.length) {
    console.error(`help: ${problems.length} problem(s)`);
    process.exit(1);
  }
  console.log(`help: ${topics.length} topics clean`);
}
