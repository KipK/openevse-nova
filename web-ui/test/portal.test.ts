import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { browserEscape } from '../src/lib/portal';
import { installFakeApi, json, networkInfo, setupInfoFixture, setupSystemFixture, stateFixture, stubHostname, type FakeApi } from './fake';

const info = setupInfoFixture();
const advance = vi.advanceTimersByTimeAsync;
const android = 'Mozilla/5.0 (Linux; Android 17; Pixel 9; wv) AppleWebKit/537.36 Chrome/140 Mobile Safari/537.36';
const androidChrome = 'Mozilla/5.0 (Linux; Android 17; Pixel 9) AppleWebKit/537.36 Chrome/140 Mobile Safari/537.36';
const iphone = 'Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148';
const mac = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)';
const desktop = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140 Safari/537.36';
let fake: FakeApi;
const infoReply = json(200, info);

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  Object.assign(infoReply, json(200, info));
  history.replaceState(null, '', '/?portal');
  fake = installFakeApi();
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture('unclaimed'))).on('GET', '/api/v1/info', infoReply);
});

afterEach(async () => {
  cleanup();
  await advance(0);
  fake.uninstall();
  history.replaceState(null, '', '/');
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  localStorage.clear();
});

async function open(agent: string) {
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(agent);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendInfo(info);
  fake.ws.last.sendState(stateFixture('unclaimed'));
  await advance(0);
  expect(screen.getByRole('heading', { name: 'Connected to Nova', level: 1 })).toBeTruthy();
}

const offer = () => screen.queryByRole('link', { name: 'Open in browser' });

it('scenario_portal_window_on_android', async () => {
  await open(android);
  expect(offer()?.getAttribute('href')).toBe(`intent://${info.hostname}.local/?from=portal#Intent;scheme=http;end`);
  expect(screen.getByRole('button', { name: 'Continue here' })).toBeTruthy();
  expect(screen.getByText('http://192.168.4.1')).toBeTruthy();
  expect(screen.getByText(`http://${info.hostname}.local`)).toBeTruthy();
  expect(screen.getAllByRole('button', { name: 'Copy' })).toHaveLength(2);
  expect(screen.queryByText(/If no browser opens/)).toBeNull();
});

it('scenario_portal_sheet_on_an_iphone', async () => {
  await open(iphone);
  expect(offer()?.getAttribute('href')).toBe('/success.html');
  expect(screen.getByText('If no browser opens, open one yourself at http://192.168.4.1.')).toBeTruthy();
  expect(screen.getByRole('button', { name: 'Continue here' })).toBeTruthy();
  expect(screen.getAllByRole('button', { name: 'Copy' }).length).toBeGreaterThan(0);
});

it('scenario_mac_captive_window', async () => {
  await open(mac);
  expect(offer()?.getAttribute('href')).toBe('/success.html');
  expect(screen.getByText(/If no browser opens.*http:\/\/192\.168\.4\.1/)).toBeTruthy();
  expect(screen.getByRole('button', { name: 'Continue here' })).toBeTruthy();
});

it('scenario_desktop_browser_on_the_portal_marker', async () => {
  await open(desktop);
  expect(offer()).toBeNull();
  expect(screen.queryByText(/If no browser opens/)).toBeNull();
  expect(screen.getByRole('button', { name: 'Continue here' })).toBeTruthy();
  expect(screen.getByText('http://192.168.4.1')).toBeTruthy();
});

it('keeps the portal page off without the marker', async () => {
  history.replaceState(null, '', '/');
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(android);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendInfo(info);
  fake.ws.last.sendState(stateFixture('unclaimed'));
  await advance(0);
  expect(screen.queryByRole('heading', { name: 'Connected to Nova' })).toBeNull();
  expect(screen.getByRole('heading', { name: 'Set up Nova', level: 1 })).toBeTruthy();
});

it('scenario_continue_here', async () => {
  await open(android);
  await fireEvent.click(screen.getByRole('button', { name: 'Continue here' }));
  await advance(0);
  expect(screen.getByRole('heading', { name: 'Set up Nova', level: 1 })).toBeTruthy();
  expect(screen.getByRole('button', { name: 'Start setup' })).toBeTruthy();
});

it('falls back to the access-point address on Android before the hostname is known', () => {
  expect(browserEscape(android, undefined)?.href).toBe('intent://192.168.4.1/?from=portal#Intent;scheme=http;end');
  expect(browserEscape(android, 'Nova-Garage')?.href).toBe('intent://nova-garage.local/?from=portal#Intent;scheme=http;end');
});

it('scenario_copy_without_a_secure_context', async () => {
  vi.stubGlobal('isSecureContext', false);
  const copied: string[] = [];
  const execCommand = vi.fn((command: string) => {
    copied.push(document.querySelector<HTMLInputElement>('input[aria-hidden]')?.value ?? '');
    return command === 'copy';
  });
  Object.defineProperty(document, 'execCommand', { value: execCommand, configurable: true });
  await open(desktop);
  await fireEvent.click(screen.getAllByRole('button', { name: 'Copy' })[0]!);
  await advance(0);
  expect(execCommand).toHaveBeenCalledWith('copy');
  expect(copied).toEqual(['http://192.168.4.1']);
  expect(screen.getByText('Copied.')).toBeTruthy();
  expect(document.querySelector('input[aria-hidden]')).toBeNull();
});

it('uses the clipboard in a secure context and says when the copy failed', async () => {
  vi.stubGlobal('isSecureContext', true);
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  await open(desktop);
  await fireEvent.click(screen.getAllByRole('button', { name: 'Copy' })[1]!);
  await advance(0);
  expect(writeText).toHaveBeenCalledWith(`http://${info.hostname}.local`);
  vi.stubGlobal('isSecureContext', false);
  Object.defineProperty(document, 'execCommand', { value: () => false, configurable: true });
  await fireEvent.click(screen.getAllByRole('button', { name: 'Copy' })[1]!);
  await advance(0);
  expect(screen.getByText('Could not copy. Select the text and copy it.')).toBeTruthy();
});

it('offers "Open in browser" again on the end page of the portal window', async () => {
  stubHostname('192.168.4.1', vi);
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture('charging')))
    .on('GET', '/api/v1/installer/system', json(200, setupSystemFixture('Maison')));
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(android);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendInfo(networkInfo({ station: { ssid: 'Maison', ipv4: '192.168.1.50', rssi_dbm: -50 }, join: { join: 1, state: 'joined' } }, info));
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(0);
  await fireEvent.click(screen.getByRole('button', { name: 'Continue here' }));
  await advance(0);
  expect(screen.getByRole('heading', { name: 'Nova is on your network', level: 1 })).toBeTruthy();
  expect(offer()?.getAttribute('href')).toBe(`intent://${info.hostname}.local/?from=portal#Intent;scheme=http;end`);
  expect(screen.getByText('http://192.168.1.50/')).toBeTruthy();
  expect(screen.getByText(`http://${info.hostname}.local`)).toBeTruthy();
});

it('learns the hostname over HTTP when the stream delivers no info (L3-1)', async () => {
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(android);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(stateFixture('unclaimed'));
  await advance(50);
  expect(fake.http.sent('GET', '/api/v1/info')).toHaveLength(1);
  expect(offer()?.getAttribute('href')).toBe(`intent://${info.hostname}.local/?from=portal#Intent;scheme=http;end`);
  expect(screen.getByText(`http://${info.hostname}.local`)).toBeTruthy();
  expect(screen.getByText(/Setup then continues in your browser at http:\/\/nova-a1b2c3\.local/)).toBeTruthy();
});

it('keeps the access-point address until the HTTP info answers', async () => {
  Object.assign(infoReply, json(500, {}));
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(android);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(stateFixture('unclaimed'));
  await advance(50);
  expect(offer()?.getAttribute('href')).toBe('intent://192.168.4.1/?from=portal#Intent;scheme=http;end');
});

it('makes "Open in browser" primary and "Continue here" secondary', async () => {
  await open(android);
  expect(offer()?.classList.contains('primary')).toBe(true);
  expect(screen.getByRole('button', { name: 'Continue here' }).classList.contains('primary')).toBe(false);
});

it('scenario_browser_page_opened_by_the_escape_has_no_portal_step (L3-2)', async () => {
  history.replaceState(null, '', '/?portal&from=portal');
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(android);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendInfo(info);
  fake.ws.last.sendState(stateFixture('unclaimed'));
  await advance(0);
  expect(screen.queryByRole('heading', { name: 'Connected to Nova' })).toBeNull();
  expect(screen.getByRole('heading', { name: 'Set up Nova', level: 1 })).toBeTruthy();
  expect(offer()).toBeNull();
  expect(location.search).toBe('');
});

it('drops ?portal from the address after "Continue here"', async () => {
  await open(android);
  expect(location.search).toBe('?portal');
  await fireEvent.click(screen.getByRole('button', { name: 'Continue here' }));
  await advance(0);
  expect(location.search).toBe('');
});

it('offers no "Open in browser" on the end page of a browser page', async () => {
  history.replaceState(null, '', '/?from=portal');
  stubHostname('192.168.4.1', vi);
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture('charging')))
    .on('GET', '/api/v1/installer/system', json(200, setupSystemFixture('Maison')));
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(android);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendInfo(networkInfo({ station: { ssid: 'Maison', ipv4: '192.168.1.50', rssi_dbm: -50 }, join: { join: 1, state: 'joined' } }, info));
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(0);
  expect(screen.getByRole('heading', { name: 'Nova is on your network', level: 1 })).toBeTruthy();
  expect(offer()).toBeNull();
});

it('scenario_android_chrome_on_the_probe_redirect_is_the_browser (L3 8.2)', async () => {
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(androidChrome);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendInfo(info);
  fake.ws.last.sendState(stateFixture('unclaimed'));
  await advance(0);
  expect(screen.queryByRole('heading', { name: 'Connected to Nova' })).toBeNull();
  expect(screen.getByRole('heading', { name: 'Set up Nova', level: 1 })).toBeTruthy();
  expect(offer()).toBeNull();
  expect(location.search).toBe('');
});
