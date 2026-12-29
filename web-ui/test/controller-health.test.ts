import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { faultText } from '../src/lib/charge';
import { setLang } from '../src/lib/i18n.svelte';
import { infoFixture, installFakeApi, json, stateFixture, type FakeApi, type Json } from './fake';

let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(1_800_000_000_000);
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  fake = installFakeApi();
});

afterEach(async () => {
  cleanup();
  await vi.advanceTimersByTimeAsync(0);
  fake.uninstall();
  history.replaceState(null, '', '/');
  vi.restoreAllMocks();
  vi.useRealTimers();
});

async function send(name: string, change?: (snapshot: Json) => void) {
  const snapshot = stateFixture(name);
  change?.(snapshot);
  fake.ws.last.sendState(snapshot);
  await tick();
}

async function start(name: string, change?: (snapshot: Json) => void, hash = '') {
  location.hash = hash;
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture(name)));
  render(App);
  await vi.advanceTimersByTimeAsync(0);
  fake.ws.last.accept();
  await send(name, change);
}

async function health(counts: Json, checks: Json = {}) {
  const info = infoFixture();
  info.controller.health.fault_counts = counts;
  Object.assign(info.controller.health.safety_checks, checks);
  fake.ws.last.sendInfo(info);
  await tick();
}

const panel = () => screen.getByRole('heading', { name: 'Charger health' }).closest('section')!;
const line = (label: string) => within(panel()).getByText(label).closest('div')!;
const value = (label: string) => line(label).querySelector('dd')!.textContent!.trim();
const banner = () => document.querySelector('.banner')!;

describe('Status shows the charger health', () => {
  it('scenario_counters', async () => {
    await start('charging', undefined, '#status');
    const requests = fake.http.requests.length;
    await health({ gfci: 0, ground: 14, stuck_relay: 0 });
    expect(value('Current leaks detected')).toBe('0');
    expect(value('Missing ground faults')).toBe('14');
    expect(value('Stuck relay faults')).toBe('0');
    expect(panel().querySelectorAll('dd')).toHaveLength(11);
    expect(panel().querySelector('button, input, select, a')).toBeNull();
    expect(panel().textContent).not.toContain('Last known values');
    expect(fake.http.requests).toHaveLength(requests);
  });

  it('says what is not reported, never on', async () => {
    await start('charging', undefined, '#status');
    await health(null, { over_current: null, boot_lock: null });
    for (const label of ['Current leaks detected', 'Missing ground faults', 'Stuck relay faults', 'Overcurrent check', 'Start-up lock']) {
      expect(value(label)).toBe('Not reported');
    }
    expect(value('Diode check')).toBe('On');
  });

  it('scenario_controller_lost', async () => {
    await start('charging', undefined, '#status');
    await health({ gfci: 0, ground: 14, stuck_relay: 0 });
    for (const name of ['link_down', 'link_syncing', 'stalled']) {
      await send('charging');
      expect(panel().textContent).not.toContain('Last known values');
      await send(name);
      expect(value('Missing ground faults')).toBe('14');
      expect(panel().textContent).toContain('Last known values');
    }
  });

  it('scenario_gfci_self_test_off', async () => {
    await start('charging', undefined, '#status');
    await health(null, { gfi_self_test: false });
    expect(value('GFCI self-test')).toBe('Off');
    expect(line('GFCI self-test').classList.contains('alert')).toBe(false);
    location.hash = '#charge';
    window.dispatchEvent(new Event('hashchange'));
    await tick();
    expect(screen.queryByText(/warnings?$/)).toBeNull();
  });

  it('scenario_ground_check_off', async () => {
    await start('charging', s => { s.warnings = ['safety_check_disabled']; });
    await health(null, { ground: false });
    const list = screen.getByText('1 warning', { exact: false }).closest('details')!;
    list.open = true;
    list.dispatchEvent(new Event('toggle'));
    await tick();
    HTMLDialogElement.prototype.showModal = function () { this.open = true; };
    await fireEvent.click(within(list).getByRole('button', { name: 'A safety check is off' }));
    const link = within(screen.getByRole('dialog', { name: 'A safety check is off' })).getByRole('link', { name: 'Charger health' });
    Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
    expect(link.getAttribute('href')).toBe('#status');
    location.hash = '#status';
    window.dispatchEvent(new Event('hashchange'));
    await tick();
    expect(value('Ground check')).toBe('Off');
    expect(line('Ground check').classList.contains('alert')).toBe(true);
    expect(line('Diode check').classList.contains('alert')).toBe(false);
  });
});

describe('The Charge screen explains a thermal reduction', () => {
  it('scenario_charging_hot', async () => {
    await start('temperature_hot', s => { s.limits.permitted_ma = 20000; });
    expect(banner().textContent).toContain('Charger hot: current lowered to 12 A.');
    expect(banner().classList.contains('warning')).toBe(true);
    expect(banner().querySelector('.banner-count')).toBeNull();
    expect(document.querySelector('.status-card')!.classList.contains('warning')).toBe(true);
    expect(screen.getByText('Allowed maximum').closest('.allowed')!.textContent).toContain('20 A');
  });

  it('scenario_hot_during_load_shedding', async () => {
    await start('temperature_hot', s => {
      s.shedding = stateFixture('sheddingFallback').shedding;
      Object.assign(s.limits, { permitted_ma: 10000, binding: 'load_shedding', temperature_ma: 6000 });
      s.limits.caps.load_shedding = 10000;
    });
    expect(banner().textContent).toMatch(/Charger hot: current lowered to 6 A\. Charging at 10 A: .+\./);
    await send('temperature_hot', s => { s.warnings = ['temperature_limited', 'clock_jump']; });
    expect(banner().querySelector('.banner-count')!.textContent).toContain('+1');
  });

  it('scenario_hot_while_following_the_sun', async () => {
    await start('solarHolding', s => {
      Object.assign(s.solar, { state: 'following', hold_left_ms: null });
      Object.assign(s.limits, { permitted_ma: 10000, temperature_ma: 6000 });
      s.limits.caps.solar = 10000;
    });
    expect(banner().querySelector('strong')!.textContent).toBe('Charger hot: current lowered to 6 A. Following the sun: up to 10 A.');
  });

  it('reads the heat out with a countdown', async () => {
    await start('solarHolding', s => { s.limits.temperature_ma = 4000; });
    expect(banner().querySelector('strong')!.textContent).toMatch(/^Charger hot: .+ 4 A\. Not enough sun: 6 A for /);
    expect(banner().querySelector('.sr-only')!.textContent).toBe('Charger hot: current lowered to 4 A. Not enough sun: 6 A, then a pause.');
  });

  it('comes after a fault and a reached limit', async () => {
    await start('fault', s => { s.limits.temperature_ma = 12000; });
    expect(document.body.textContent).not.toContain('Charger hot');
    await send('session_limit_reached_energy', s => { s.limits.temperature_ma = 12000; });
    expect(banner().textContent).not.toContain('Charger hot');
  });

  it('ends with the reduction', async () => {
    await start('temperature_hot');
    await send('charging');
    expect(document.body.textContent).not.toContain('Charger hot');
    expect(document.querySelector('.status-card')!.classList.contains('accent')).toBe(true);
  });
});

describe('Controller faults have a name', () => {
  it('scenario_cable_fault', async () => {
    await start('fault', s => { s.status.fault_state = 16; });
    expect(screen.getByText('No cable rating found (code 16)')).toBeTruthy();
  });

  it('scenario_unknown_fault', async () => {
    await start('fault', s => { s.status.fault_state = 13; });
    expect(screen.getByText('Unknown controller fault (code 13)')).toBeTruthy();
  });

  it.each(['en', 'fr'] as const)('names every fault state of the controller, %s', lang => {
    setLang(lang);
    const unknown = faultText(13).replace('13', '');
    const names = [4, 5, 6, 7, 8, 9, 10, 11, 14, 15, 16, 17].map(code => {
      expect(faultText(code)).toContain(`(code ${code})`);
      return faultText(code).replace(String(code), '');
    });
    expect(new Set(names).size).toBe(12);
    expect(names).not.toContain(unknown);
  });
});

describe('Charger status and an old controller', () => {
  const warnings = () => screen.getByText('Warnings').closest('div')!;
  async function version(firmware: string) {
    const info = infoFixture();
    info.controller.firmware = firmware;
    fake.ws.last.sendInfo(info);
    await tick();
  }

  it('scenario_old_controller', async () => {
    await start('charging', undefined, '#status');
    for (const firmware of ['7.1.3.EU', 'D7.1.3', '8.2.1']) {
      await version(firmware);
      expect(warnings().textContent).toContain(`Controller too old (${firmware}): 8.2.3 or later needed`);
      expect(warnings().textContent).not.toContain('No warnings');
      expect(warnings().classList).toContain('alert');
      expect(within(warnings()).getByRole('button', { name: /Controller firmware/ })).toBeTruthy();
    }
  });

  it('scenario_recent_or_unreadable_version', async () => {
    await start('charging', undefined, '#status');
    expect(warnings().textContent).not.toContain('too old');
    for (const firmware of ['8.2.3', '8.2.3.T2', '8.10.0', 'D9.0.0.legacy', '10.0.0', 'unknown', '']) {
      await version(firmware);
      expect(warnings().textContent, firmware).not.toContain('too old');
      expect(warnings().classList, firmware).not.toContain('alert');
    }
  });
});
