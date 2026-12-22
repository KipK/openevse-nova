import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import en from '../src/locales/en.json';
import fr from '../src/locales/fr.json';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { apiError, infoFixture, installFakeApi, json, stateFixture, type FakeApi, type Json } from './fake';

const login = '/api/v1/auth/login';
const path = '/api/v1/installer/shedding';
const mqttPath = '/api/v1/installer/mqtt';
const limitsPath = '/api/v1/installer/limits';
const advance = vi.advanceTimersByTimeAsync;
const stored = { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 };
const mqtt = {
  enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova-garage', user: '', base_topic: 'nova/garage',
  grid_power_topic: 'meter/power', grid_current_l1_topic: '', grid_current_l2_topic: '', grid_current_l3_topic: '',
  grid_voltage_topic: '', grid_power_limit_topic: '', use_retained: false, password_set: false,
  status: {
    state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800,
    dropped: { retained: 0, unknown_topic: 0, oversized: 0 },
    readings: { grid_power: null, grid_current_l1: null, grid_current_l2: null, grid_current_l3: null, grid_voltage: null, grid_power_limit: null },
  },
};
const limits = { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false };
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(1_800_000_000_000);
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  fake = installFakeApi();
});

afterEach(async () => {
  cleanup();
  await advance(0);
  fake.uninstall();
  history.replaceState(null, '', '/');
  vi.restoreAllMocks();
  vi.useRealTimers();
  localStorage.clear();
  sessionStorage.clear();
});

async function open(hash: string, snapshot: Json) {
  history.replaceState(null, '', hash);
  fake.http.on('GET', '/api/v1/state', json(200, snapshot));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot);
  fake.ws.last.sendInfo(infoFixture());
  await advance(0);
}

async function unlock() {
  const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
  pin.value = 'nova123';
  await fireEvent.submit(pin.form!);
  await advance(0);
  await advance(0);
}

async function section(settings: Json = stored, snapshot: Json = stateFixture('sheddingActive'), topics: Json = {}) {
  fake.http.on('POST', login, json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', path, json(200, settings))
    .on('GET', mqttPath, json(200, { ...mqtt, ...topics }))
    .on('GET', limitsPath, json(200, limits));
  await open('#shedding', snapshot);
  await unlock();
}

const field = (label: string | RegExp) => screen.getByLabelText<HTMLInputElement>(label);
const panel = () => document.querySelector('[aria-labelledby="shedding-status-title"]')!;
const delayLabel = 'Meter value is too old after (seconds)';

describe('Load shedding section', () => {
  it('scenario_open_load_shedding', async () => {
    await section();
    expect(screen.getByRole('heading', { name: 'Load shedding' })).toBeTruthy();
    expect(screen.queryByText('Planned for a later version.')).toBeNull();
    expect(field('Enable load shedding').checked).toBe(true);
    expect(field('Power limit (W)').value).toBe('9000');
    expect(field('Current limit per phase (A)').value).toBe('');
    expect(field(delayLabel).value).toBe('60');
    expect(field('When meter values stop arriving').value).toBe('stop');
    expect(field('Wait before raising the current (seconds)').value).toBe('60');
    expect(screen.getByText(/For a 9 kVA supply, enter about 9000\./)).toBeTruthy();
    expect(screen.getByText(/use the power limit alone/)).toBeTruthy();
    expect(panel().textContent).toContain('Watching the house supply');
    expect(panel().textContent).toContain('25 A');
    expect(panel().textContent).toContain('3,000 W');
    expect(panel().textContent).toContain('0:02 ago');
    expect(screen.queryByText(/needs the grid power topic/)).toBeNull();
    // It follows the stream without a refresh control.
    fake.ws.last.sendState(stateFixture('sheddingBinding'));
    await tick();
    expect(panel().textContent).toContain('6,500 W');
    expect(panel().textContent).toContain('11 A');
  });

  it('asks for the installer password without a session', async () => {
    await open('#shedding', stateFixture('charging'));
    expect(screen.getByLabelText('Installer password')).toBeTruthy();
    expect(screen.queryByLabelText('Power limit (W)')).toBeNull();
  });

  it('scenario_power_limit_without_a_power_topic', async () => {
    await section(stored, stateFixture('sheddingActive'), { grid_power_topic: '' });
    expect(screen.getByText(/The power limit needs the grid power topic in the MQTT section\./)).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Open MQTT' }).getAttribute('href')).toBe('#mqtt');
  });

  it('names the current topic that is missing', async () => {
    await section({ ...stored, power_limit_w: null, current_limit_ma: 45000 });
    expect(field('Current limit per phase (A)').value).toBe('45');
    expect(screen.getByText(/needs the L1 current topic in the MQTT section/)).toBeTruthy();
  });

  it('sends the whole document, amperes as milliamperes', async () => {
    fake.http.on('PUT', path, json(200, { ...stored, current_limit_ma: 45000 }));
    await section();
    await fireEvent.input(field('Current limit per phase (A)'), { target: { value: '45' } });
    await fireEvent.submit(field('Power limit (W)').form!);
    await advance(0);
    expect(JSON.parse(fake.http.sent('PUT', path)[0]!.body!)).toEqual({ ...stored, current_limit_ma: 45000 });
    expect(screen.getByText('Saved and applied.')).toBeTruthy();
  });

  it('scenario_refused_by_validation', async () => {
    fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'refresh_delay_s', min: 5, max: 600 }));
    await section();
    await fireEvent.input(field('Power limit (W)'), { target: { value: '8000' } });
    await fireEvent.input(field(delayLabel), { target: { value: '2' } });
    await fireEvent.submit(field('Power limit (W)').form!);
    await advance(0);
    const delay = field(delayLabel);
    expect(delay.getAttribute('aria-invalid')).toBe('true');
    expect(document.getElementById('shedding-refresh_delay_s-error')!.textContent).toBe('Enter a number from 5 to 600.');
    expect(delay.value).toBe('2');
    expect(field('Power limit (W)').value).toBe('8000');
    expect(field('Power limit (W)').getAttribute('aria-invalid')).toBe('false');
  });

  it('explains a save with no limit, and one before the installer limits', async () => {
    fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'power_limit_w', min: 1000, max: 500000 }),
      apiError(409, 'limits_not_set'));
    await section();
    await fireEvent.input(field('Power limit (W)'), { target: { value: '' } });
    await fireEvent.submit(field('Power limit (W)').form!);
    await advance(0);
    expect(screen.getByText('Set a power limit or a current limit, or turn load shedding off.')).toBeTruthy();
    await fireEvent.submit(field('Power limit (W)').form!);
    await advance(0);
    expect(screen.getByText(/Save the maximum current of the charger first\./)).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Open Installer' })).toBeTruthy();
  });

  it('scenario_meter_data_too_old', async () => {
    await section(stored, stateFixture('sheddingFallback'));
    expect(panel().textContent).toContain('The meter has not sent a recent value.');
    expect(panel().textContent).toContain('Charging is paused until it does, then resumes by itself.');
    expect(panel().textContent).toContain('1:10 ago');
    expect(panel().textContent).toContain('Too old');
  });

  it('scenario_waiting_for_readings', async () => {
    const snapshot = stateFixture('sheddingFallback');
    snapshot.shedding.reason = 'waiting_readings';
    snapshot.shedding.inputs.grid_power.status = 'waiting';
    await section(stored, snapshot);
    expect(panel().textContent).toContain('Nova is waiting for a second meter reading.');
    expect(panel().textContent).toContain('Charging resumes by itself once it arrives.');
  });

  it('keeps working with a state from before load shedding', async () => {
    const snapshot = stateFixture('charging');
    delete snapshot.shedding;
    delete snapshot.limits.caps.load_shedding;
    delete snapshot.installer.shedding_rev;
    await section(stored, snapshot);
    expect(field('Power limit (W)').value).toBe('9000');
    expect(panel()).toBeNull();
  });
});

describe('MQTT section', () => {
  async function mqttSection(phases: 1 | 3, snapshot: Json, document_: Json = mqtt) {
    fake.http.on('POST', login, json(200, { token: '0123456789abcdef0123456789abcdef' }))
      .on('GET', mqttPath, json(200, document_)).on('GET', limitsPath, json(200, { ...limits, phases }));
    await open('#mqtt', snapshot);
    await unlock();
  }

  it('scenario_single_phase_unit', async () => {
    await mqttSection(1, stateFixture('charging'));
    expect(field('Current of the phase the charger is on (A)').id).toBe('mqtt-grid_current_l1_topic');
    expect(field('Power limit topic (W, optional)').value).toBe('');
    expect(screen.queryByText(/Load shedding is on/)).toBeNull();
  });

  it('keeps the L1 label on a three-phase unit', async () => {
    await mqttSection(3, stateFixture('charging'));
    expect(field('Grid current L1 topic (A)').id).toBe('mqtt-grid_current_l1_topic');
  });

  it('scenario_save_with_shedding_on', async () => {
    fake.http.on('PUT', mqttPath, json(200, mqtt));
    await mqttSection(1, stateFixture('sheddingActive'));
    expect(screen.getByText(/Load shedding is on\. After saving, charging pauses/)).toBeTruthy();
    expect(fake.http.sent('PUT', mqttPath)).toHaveLength(0);
  });

  it('neither shows nor sends the power limit topic of a unit without it', async () => {
    const { grid_power_limit_topic: _, ...old } = mqtt;
    fake.http.on('PUT', mqttPath, json(200, old));
    await mqttSection(1, stateFixture('charging'), old);
    expect(screen.queryByLabelText('Power limit topic (W, optional)')).toBeNull();
    await fireEvent.submit(field(/Broker host/).form!);
    await advance(0);
    expect(JSON.parse(fake.http.sent('PUT', mqttPath)[0]!.body!)).not.toHaveProperty('grid_power_limit_topic');
  });
});

describe('Charge screen', () => {
  const banner = () => document.querySelector('.banner')!.textContent!;
  const paused = (cap: number, shedding: Json) => {
    const snapshot = stateFixture('sheddingFallback');
    snapshot.limits.permitted_ma = cap;
    snapshot.limits.caps.load_shedding = cap;
    Object.assign(snapshot.shedding, shedding);
    return snapshot;
  };

  it('scenario_limited_by_shedding', async () => {
    // jsdom has no modal dialogs.
    Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: () => {} });
    onTestFinished(() => { Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal'); });
    await open('#charge', stateFixture('sheddingBinding'));
    expect(banner()).toContain('Reduced to 11 A to protect the house supply.');
    await fireEvent.click(screen.getByRole('button', { name: 'Details' }));
    expect(screen.getByText('Load shedding').parentElement!.textContent).toContain('11 A');
  });

  it('scenario_paused_for_lack_of_room', async () => {
    await open('#charge', paused(4000, { state: 'active', fallback: null, reason: null }));
    expect(banner()).toContain('Paused: the house uses too much. Resumes by itself.');
    expect(screen.queryByText(en['charge.gate.below_minimum'])).toBeNull();
    expect(document.querySelector('.banner-count')).toBeNull();
  });

  it('scenario_paused_in_the_6_a_fallback', async () => {
    await open('#charge', paused(4000, { fallback: 'min' }));
    expect(banner()).toContain('the last meter values left no room for the car');
    expect(banner()).toContain('after new ones');
  });

  it('scenario_paused_by_the_fallback', async () => {
    await open('#charge', stateFixture('sheddingFallback'));
    expect(banner()).toContain('Paused: the meter has not sent a recent value. Resumes by itself.');
    expect(screen.getAllByText(en['charge.gate.load_shedding']).length).toBeGreaterThan(0);
    expect(screen.queryByText(en['charge.gate.below_minimum'])).toBeNull();
  });

  it('charges at 6 A in the min fallback and says why', async () => {
    await open('#charge', paused(6000, { fallback: 'min' }));
    expect(banner()).toContain('Charging at 6 A: the meter has not sent a recent value.');
  });

  it('does not promise a resume when an installer must act, or the user paused', async () => {
    await open('#charge', paused(0, { reason: 'settings_unreadable' }));
    expect(banner()).toContain('the load shedding settings were lost. An installer must fix Load shedding.');
    const held = paused(0, {});
    held.status.paused_by = 'user_pause';
    fake.ws.last.sendState(held);
    await tick();
    expect(banner()).toContain('No room to charge now');
    expect(banner()).not.toContain('Resumes');
  });

  it('names shedding, not the minimum, when a resume is refused', async () => {
    const snapshot = stateFixture('sheddingFallback');
    snapshot.status.paused_by = 'user_pause';
    fake.http.on('POST', '/api/v1/commands/resume', apiError(409, 'gate_closed', { gates: ['below_minimum'] }));
    await open('#charge', snapshot);
    await fireEvent.click(document.querySelector<HTMLButtonElement>('.main-action')!);
    await advance(0);
    expect(screen.getByText(`Charging blocked: ${en['charge.gate.load_shedding']}.`)).toBeTruthy();
  });
});

// The wording rule of the change: no protocol term in a shedding text. Only the notices that send the installer to a
// field of the MQTT section name it as that section does.
it('writes shedding texts in everyday words', () => {
  for (const messages of [en, fr]) {
    for (const [key, text] of Object.entries(messages)) {
      if (!key.includes('shedding') && key !== 'installer.voltage_hint') continue;
      if (key === 'mqtt.shedding_save_warning') continue;
      expect(text, key).not.toMatch(/retained|retenue|payload|\bN1\b|fallback|micrologiciel/i);
      if (!key.startsWith('shedding.needs_')) expect(text, key).not.toMatch(/topic/i);
    }
  }
});
