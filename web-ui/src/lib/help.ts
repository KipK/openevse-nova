// The help texts (change m2-online-help): topics, format, limits and reading. No runtime import: scripts/help.mjs
// loads this file with plain Node, so that the check and the window cannot disagree.

export const topics = [
  'measurements', 'grid_power', 'grid_voltage', 'grid_current', 'grid_power_limit', 'use_retained', 'mqtt',
  'home_assistant',
  'shedding', 'power_limit', 'current_limit', 'refresh_delay', 'fallback', 'rise_filter',
  'extra_host_names', 'solar', 'solar_reference', 'home_battery', 'accepted_grid_power', 'solar_hold', 'battery_power',
  'solar_power', 'vehicle', 'wake', 'session_limit', 'schedule', 'goal', 'time_zone', 'boost', 'badge',
  'old_controller', 'input_token', 'grid_overrun', 'update', 'language',
] as const;
export type Topic = (typeof topics)[number];

/** Reading stops beyond this many characters. */
export const MAX_READ = 4096;
/** What the project check accepts in a file. */
export const MAX_FILE = 1500;
/** For everything, the English fallback included. */
export const TIMEOUT_MS = 10_000;

const project = 'KipK/openevse-nova';

export interface HelpText {
  /** A paragraph has one item. In an item, the odd parts are bold. */
  blocks: { list: boolean; items: string[][] }[];
  link: { text: string; path: string };
}

/** Null for anything that is not a help text. The link can only name a section of a file below `docs/`. */
export function parseHelp(source: string): HelpText | null {
  const blocks = source.trimEnd().split(/\n\n+/);
  const link = /^\[([^\]\n]+)\]\(\.\.\/\.\.\/([\w/-]+\.md#[^\s()]+)\)$/.exec(blocks.pop()!);
  // The title is one line: anything right under it would be lost without a word.
  if (source.includes('\r') || !/^# .*$/.test(blocks.shift() ?? '') || !link) return null;
  return {
    blocks: blocks.map(block => {
      const list = block.startsWith('- ');
      return { list, items: (list ? block.slice(2).split('\n- ') : [block]).map(item => item.split(/\*\*([^*]+)\*\*/)) };
    }),
    link: { text: link[1]!, path: link[2]! },
  };
}

/** A published version: the tag of its release, with three numbers and a beta number as Nova accepts them. */
export const published = /^v(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})(-beta\.[1-9]\d?)?$/;

/** The tag of a published version, or `main` for any other build. */
export const helpRef = (build?: string) => build && published.test(build) ? build : 'main';

export const guideUrl = (ref: string, path: string) => `https://github.com/${project}/blob/${ref}/docs/${path}`;

async function readText(response: Response) {
  const reader = response.body!.getReader();
  const decoder = new TextDecoder();
  let text = '';
  for (;;) {
    const { done, value } = await reader.read();
    text += done ? decoder.decode() : decoder.decode(value, { stream: true });
    if (text.length > MAX_READ) {
      void reader.cancel();
      throw new Error('help too long');
    }
    if (done) return text;
  }
}

/** One text from GitHub, outside the queue that serves Nova and without any credential. Rejects on every failure. */
export async function readHelp(topic: Topic, lang: string, ref: string, abort: AbortController) {
  const timer = setTimeout(() => abort.abort(), TIMEOUT_MS);
  try {
    // A missing translation is answered 404: the English text stands in.
    for (const code of new Set([lang, 'en'])) {
      const response = await fetch(`https://raw.githubusercontent.com/${project}/${ref}/docs/help/${code}/${topic}.md`,
        { signal: abort.signal, credentials: 'omit', referrerPolicy: 'no-referrer' });
      if (!response.ok) continue;
      const text = parseHelp(await readText(response));
      if (!text) break;
      return { ...text, lang: code };
    }
    throw new Error('no help');
  } finally {
    clearTimeout(timer);
  }
}
