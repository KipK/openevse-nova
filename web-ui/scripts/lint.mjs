// Source lints run by `npm run check` (design D11, D12, I4, I11; task 4.3).
//  literal-text   a literal user-visible text in a Svelte template: a text node, a `{"string"}` child, or a text attribute
//                 (title, aria-label, placeholder, alt, ...), on an element or on a component prop that is not in COMPONENT_NON_TEXT
//  html-tag       `{@html}`, `innerHTML`, `outerHTML`, `insertAdjacentHTML` (I11: untrusted strings are rendered as text)
//  storage-api    IndexedDB, cookies (I4)
//  local-storage  localStorage or sessionStorage outside src/lib/prefs.ts, or in it with another key than nova.lang and
//                 nova.theme (localStorage) or nova.session (sessionStorage) (I4)
//  global-access  a computed access on window / globalThis / document / self whose key is not a string literal
//                 (`window['local' + 'Storage']`), outside the preferences module
//  hex-colour     a hex colour in a <style> block or a style attribute: colours come from tokens.css (D12)
// Code is checked on its syntax tree (TypeScript for .ts/.js, the Svelte compiler for .svelte), never by regex on text.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from 'svelte/compiler';
import ts from 'typescript';

export const PREFS_PATH = 'src/lib/prefs.ts';
const ALLOWED_KEYS = { localStorage: ['nova.lang', 'nova.theme'], sessionStorage: ['nova.session'] };
const STORAGE_METHODS = new Set(['getItem', 'setItem', 'removeItem']);
const TEXT_ATTRIBUTES = new Set(['title', 'aria-label', 'aria-description', 'aria-valuetext', 'aria-placeholder', 'aria-roledescription', 'placeholder', 'alt']);
/** Component props that carry a code or an identifier, never text. Extend it when a component adds such a prop. */
const COMPONENT_NON_TEXT = new Set([
  'class', 'id', 'part', 'type', 'name', 'href', 'src', 'for', 'role', 'lang', 'dir', 'key', 'style', 'rel', 'target', 'method', 'action',
  'autocomplete', 'inputmode', 'pattern', 'min', 'max', 'step', 'tabindex', 'variant', 'tone', 'level', 'kind', 'size', 'align',
  'color', 'icon', 'orientation', 'to', 'unsaved', 'topic',
]);
const BANNED_NAMES = {
  __proto__: null, // `in` must not find toString and the other names that every object has
  localStorage: 'local-storage',
  sessionStorage: 'local-storage',
  indexedDB: 'storage-api',
  cookieStore: 'storage-api',
  innerHTML: 'html-tag',
  outerHTML: 'html-tag',
  insertAdjacentHTML: 'html-tag',
};
const BANNED_MESSAGE = {
  'local-storage': (name) => `${name} is only for ${PREFS_PATH}`,
  'storage-api': (name) => `${name} is not allowed (I4)`,
  'html-tag': (name) => `${name}: HTML string injection is not allowed (I11)`,
};
const GLOBALS = new Set(['window', 'globalThis', 'document', 'self']);
const HAS_LETTER = /\p{L}/u;
const HEX_COLOUR = /#[0-9a-fA-F]{3,8}\b/;

const lineOf = (text, offset) => text.slice(0, offset).split('\n').length;

/** `report(rule, offset, message)` collects one finding. */
function reporter(text, found) {
  return (rule, offset, message) => found.push({ rule, line: lineOf(text, offset), message });
}

// ---------- TypeScript / JavaScript files ----------

function isDocument(expr) {
  return (ts.isIdentifier(expr) && expr.text === 'document') || (ts.isPropertyAccessExpression(expr) && expr.name.text === 'document');
}

const stringKey = (n) => (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n) ? n.text : null);

/** `localStorage.getItem('nova.lang')` and its siblings, with a literal key allowed for that storage: the only accepted use. */
function isAllowedStorageUse(id) {
  const access = id.parent;
  if (!ts.isPropertyAccessExpression(access) || access.expression !== id || !STORAGE_METHODS.has(access.name.text)) return false;
  const call = access.parent;
  if (!ts.isCallExpression(call) || call.expression !== access) return false;
  const key = call.arguments[0] && stringKey(call.arguments[0]);
  return key !== null && key !== undefined && ALLOWED_KEYS[id.text].includes(key);
}

function lintTs(path, text, found) {
  const report = reporter(text, found);
  const kind = path.endsWith('.ts') ? ts.ScriptKind.TS : ts.ScriptKind.JS;
  const source = ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true, kind);
  const inPrefs = path === PREFS_PATH;

  const visit = (node) => {
    if (ts.isIdentifier(node) && node.text in BANNED_NAMES) {
      const rule = BANNED_NAMES[node.text];
      if (!(rule === 'local-storage' && inPrefs && isAllowedStorageUse(node))) {
        const detail = inPrefs && rule === 'local-storage' ? `only getItem, setItem or removeItem with a literal key: ${ALLOWED_KEYS[node.text].join(' or ')}` : null;
        report(rule, node.getStart(source), detail ? `${node.text} in prefs: ${detail}` : BANNED_MESSAGE[rule](node.text));
      }
    } else if (ts.isPropertyAccessExpression(node) && node.name.text === 'cookie' && isDocument(node.expression)) {
      report('storage-api', node.getStart(source), 'document.cookie is not allowed (I4)');
    } else if (ts.isElementAccessExpression(node)) {
      const key = stringKey(node.argumentExpression);
      if (key !== null) {
        if (key in BANNED_NAMES) report(BANNED_NAMES[key], node.getStart(source), BANNED_MESSAGE[BANNED_NAMES[key]](`['${key}']`));
        else if (key === 'cookie' && isDocument(node.expression)) report('storage-api', node.getStart(source), "document['cookie'] is not allowed (I4)");
      } else if (!inPrefs && ts.isIdentifier(node.expression) && GLOBALS.has(node.expression.text)) {
        report('global-access', node.getStart(source), `computed access on ${node.expression.text} hides which global is used: name it with a literal`);
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
}

// ---------- Svelte files ----------

/** Nodes of a Svelte or ESTree tree, with their parent. */
function* walk(node, parent = null) {
  if (Array.isArray(node)) {
    for (const n of node) yield* walk(n, parent);
  } else if (node && typeof node === 'object') {
    const typed = typeof node.type === 'string';
    if (typed) yield [node, parent];
    if (typed && node.type === 'Attribute') return; // its value is checked by name, not as a text node
    for (const [key, v] of Object.entries(node)) if (key !== 'metadata' && v && typeof v === 'object') yield* walk(v, typed ? node : parent);
  }
}

/** The string literals an expression can evaluate to directly: `"a"`, `` `a` ``, either branch of `?:`, either side of `||`, `&&`, `??`. */
function stringLiterals(expr) {
  switch (expr?.type) {
    case 'Literal':
      return typeof expr.value === 'string' ? [expr.value] : [];
    case 'TemplateLiteral':
      return expr.quasis.map((q) => q.value.cooked ?? q.value.raw);
    case 'ConditionalExpression':
      return [...stringLiterals(expr.consequent), ...stringLiterals(expr.alternate)];
    case 'LogicalExpression':
      return [...stringLiterals(expr.left), ...stringLiterals(expr.right)];
    default:
      return [];
  }
}

/** String values of an attribute: its text parts and the literals in its expression parts. */
function attributeStrings(attribute) {
  const values = attribute.value === true ? [] : [attribute.value].flat();
  return values.flatMap((v) => (v.type === 'Text' ? [v.data] : v.type === 'ExpressionTag' ? stringLiterals(v.expression) : []));
}

function lintSvelteTemplate(text, ast, found) {
  const report = reporter(text, found);
  for (const [node, parent] of walk(ast.fragment)) {
    if (node.type === 'Text' && HAS_LETTER.test(node.data)) {
      report('literal-text', node.start, `literal text "${node.data.trim().slice(0, 40)}": use t('key')`);
    } else if (node.type === 'ExpressionTag') {
      for (const s of stringLiterals(node.expression)) {
        if (HAS_LETTER.test(s)) report('literal-text', node.start, `literal text {"${s.trim().slice(0, 40)}"}: use t('key')`);
      }
    } else if (node.type === 'HtmlTag') {
      report('html-tag', node.start, '{@html} is not allowed (I11)');
    } else if (node.type === 'Attribute') {
      const name = node.name.toLowerCase();
      const onComponent = parent && (parent.type === 'Component' || parent.type === 'SvelteComponent');
      const isText = TEXT_ATTRIBUTES.has(name) || (onComponent && !COMPONENT_NON_TEXT.has(name) && !name.startsWith('data-') && !name.startsWith('on') && !name.startsWith('aria-'));
      if (isText) {
        for (const s of attributeStrings(node)) {
          if (HAS_LETTER.test(s)) report('literal-text', node.start, `literal text in ${node.name}="${s.slice(0, 40)}": use t('key')`);
        }
      }
      if (name === 'style') {
        for (const s of attributeStrings(node)) if (HEX_COLOUR.test(s)) report('hex-colour', node.start, `hex colour in style attribute: use a token from tokens.css`);
      }
    } else if (node.type === 'StyleDirective') {
      for (const s of attributeStrings(node)) if (HEX_COLOUR.test(s)) report('hex-colour', node.start, `hex colour in style:${node.name}: use a token from tokens.css`);
    }
  }
}

function lintSvelteStyle(text, ast, found) {
  const content = ast.css?.content;
  if (!content) return;
  const report = reporter(text, found);
  // a declaration value; a `#abc` before a `{` is an id selector, not a colour
  for (const m of content.styles.matchAll(/([\w-]+)\s*:([^;{}]*)(?=[;}]|$)/g)) {
    if (HEX_COLOUR.test(m[2])) report('hex-colour', content.start + m.index, `hex colour in <style> (${m[1]}): use a token from tokens.css`);
  }
}

function lintSvelteCode(text, ast, found) {
  const report = reporter(text, found);
  for (const root of [ast.instance, ast.module, ast.fragment]) {
    for (const [node] of walk(root)) {
      if (node.type === 'Identifier' && node.name in BANNED_NAMES) {
        report(BANNED_NAMES[node.name], node.start, BANNED_MESSAGE[BANNED_NAMES[node.name]](node.name));
      } else if (node.type === 'MemberExpression') {
        const { object, property, computed } = node;
        if (!computed && property.name === 'cookie' && object.type === 'Identifier' && object.name === 'document') {
          report('storage-api', node.start, 'document.cookie is not allowed (I4)');
        } else if (computed) {
          const key = property.type === 'Literal' && typeof property.value === 'string' ? property.value : null;
          if (key !== null) {
            if (key in BANNED_NAMES) report(BANNED_NAMES[key], node.start, BANNED_MESSAGE[BANNED_NAMES[key]](`['${key}']`));
            else if (key === 'cookie' && object.type === 'Identifier' && object.name === 'document') report('storage-api', node.start, "document['cookie'] is not allowed (I4)");
          } else if (object.type === 'Identifier' && GLOBALS.has(object.name)) {
            report('global-access', node.start, `computed access on ${object.name} hides which global is used: name it with a literal`);
          }
        }
      }
    }
  }
}

/** @returns {{rule: string, line: number, message: string}[]} `path` is relative to web-ui/ and decides the kind. */
export function lintSource(path, text) {
  const found = [];
  if (path.endsWith('.svelte')) {
    const ast = parse(text, { modern: true });
    lintSvelteTemplate(text, ast, found);
    lintSvelteStyle(text, ast, found);
    lintSvelteCode(text, ast, found);
  } else {
    lintTs(path, text, found);
  }
  return found;
}

function* files(dir) {
  for (const name of readdirSync(dir).sort()) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) yield* files(p);
    else if (/\.(svelte|ts|js|mjs)$/.test(name)) yield p;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const root = fileURLToPath(new URL('..', import.meta.url));
  let count = 0;
  let n = 0;
  for (const file of files(join(root, 'src'))) {
    const rel = relative(root, file);
    n += 1;
    for (const f of lintSource(rel, readFileSync(file, 'utf8'))) {
      console.error(`${rel}:${f.line}: [${f.rule}] ${f.message}`);
      count += 1;
    }
  }
  if (count) {
    console.error(`lint: ${count} problem(s)`);
    process.exit(1);
  }
  console.log(`lint: ${n} source files clean`);
}
