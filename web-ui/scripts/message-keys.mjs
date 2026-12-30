/**
 * Shorten the message keys of a built script, in the table and where they are used, about 1 kB less after gzip.
 * A key that the code may build from parts (`'warning.' + code`, a plural) keeps its name.
 * `program` is the parsed `code`.
 */
export function shortenKeys(code, program, keys) {
  const known = new Set(keys);
  const uses = [];
  const parts = new Set();
  (function walk(node, parent) {
    if (Array.isArray(node)) node.forEach(child => walk(child, parent));
    if (typeof node?.type !== 'string') return;
    const text = node.type === 'Literal' ? node.value
      : node.type === 'TemplateLiteral' && !node.expressions.length ? node.quasis[0].value.cooked : undefined;
    if (typeof text === 'string') {
      if (known.has(text)) uses.push({ key: text, start: node.start, end: node.end });
      if (parent?.operator === '+' || /^[._]|[._]$/.test(text)) parts.add(text);
      return;
    }
    // A key built by a template starts with its first text or ends with its last one.
    if (node.type === 'TemplateLiteral') for (const index of [0, -1]) parts.add(node.quasis.at(index).value.cooked);
    for (const name in node) if (typeof node[name] === 'object') walk(node[name], node);
  })(program);
  const built = [...parts].filter(part => part.length > 1);
  /** Whether the code may build this key, or another one from it. */
  function mayBeBuilt(key) {
    return /\.(one|other)$/.test(key)
      || built.some(part => key.startsWith(part) || key.endsWith(part) || known.has(key + part));
  }
  const names = new Map();
  for (const { key } of uses) {
    if (names.has(key) || mayBeBuilt(key)) continue;
    // Never a whole number, that an object would sort first: the French texts follow the order of the table.
    names.set(key, '~' + names.size.toString(36));
  }
  let short = '';
  let end = 0;
  for (const use of uses.sort((a, b) => a.start - b.start)) {
    if (!names.has(use.key)) continue;
    short += code.slice(end, use.start) + JSON.stringify(names.get(use.key));
    end = use.end;
  }
  return short + code.slice(end);
}
