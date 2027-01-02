// One JSON file per language, as in web-ui: a translation is a new file, nothing else to change.
const files = import.meta.glob<Record<string, string>>('./locales/*.json', { eager: true, import: 'default' });
export const texts = Object.fromEntries(Object.entries(files).map(([path, value]) => [path.slice('./locales/'.length, -'.json'.length), value]));
export const languages = Object.keys(texts).sort().map((code) => ({
  code,
  name: new Intl.DisplayNames([code], { type: 'language' }).of(code) ?? code,
}));

/** The first language of the browser that the page has, else English. Nothing is stored. */
export const pick = (wanted: readonly string[]) =>
  wanted.map((tag) => tag.toLowerCase().split('-')[0]!).find((code) => code in texts) ?? 'en';

let lang = $state('en');
export const getLang = () => lang;
export function setLang(code: string) {
  lang = code;
  document.documentElement.lang = code;
  document.title = `OpenEVSE Nova – ${t('title')}`;
}

export const t = (key: string, params: Record<string, string> = {}): string =>
  (texts[lang]?.[key] ?? texts.en![key] ?? key).replace(/\{(\w+)\}/g, (all, name: string) => params[name] ?? all);

/** The guides exist in every language of the page. */
export const guides = () => {
  const folder = `https://github.com/KipK/openevse-nova/blob/main/docs/${lang}`;
  return { commands: `${folder}/install-usb.md`, setup: `${folder}/installation.md` };
};
