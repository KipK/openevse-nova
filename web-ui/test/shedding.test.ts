import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import en from '../src/locales/en.json';
import fr from '../src/locales/fr.json';
import App from '../src/App.svelte';
import { setLang, t } from '../src/lib/i18n.svelte';
import { apiError, infoFixture, installFakeApi, json, stateFixture, type FakeApi, type Json } from './fake';

const login = '/api/v1/auth/login';
const path = '/api/v1/installer/shedding';
const metersPath = '/api/v1/installer/measurements';
const advance = vi.advanceTimersByTimeAsync;
const stored = { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 };
const meters = {
  grid_power_topic: 'meter/power', grid_current_l1_topic: '', grid_current_l2_topic: '', grid_current_l3_topic: '',
  grid_voltage_topic: '', grid_power_limit_topic: '', use_retained: false, http_inputs: [], mqtt_state: 'connected',
  readings: { grid_power: null, grid_voltage: null, grid_current_l1: null, grid_current_l2: null, grid_current_l3: null, grid_power_limit: null },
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

async function open(hash: string, snapshot: Json, phases: 1 | 3 | null = 1) {
  history.replaceState(null, '', hash);
  fake.http.on('GET', '/api/v1/state', json(200, snapshot));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot);
  fake.ws.last.sendInfo({ ...infoFixture(), phases });
  await advance(0);
}

async function unlock() {
  const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
  pin.value = 'nova123';
  await fireEvent.submit(pin.form!);
  await advance(0);
  await advance(0);
}

async function section(settings: Json = stored, snapshot: Json = stateFixture('sheddingActive'), topics: Json = {}, phases: 1 | 3 | null = 1) {
  fake.http.on('POST', login, json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', path, json(200, settings))
    .on('GET', metersPath, json(200, { ...meters, ...topics }));
  await open('#shedding', snapshot, phases);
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
    expect(field('Power limit (W or VA)').value).toBe('9000');
    expect(field('Current limit per phase (A)').value).toBe('');
    expect(field(delayLabel).value).toBe('60');
    expect(field('When meter values stop arriving').value).toBe('stop');
    expect(field('Wait before raising the current (seconds)').value).toBe('60');
    expect(screen.getByText(/9 kVA: 9000\./)).toBeTruthy();
    expect(screen.getByText(/45 A main breaker: 45\./)).toBeTruthy();
    expect(panel().textContent).toContain('Watching the house supply');
    expect(panel().textContent).toContain('25 A');
    expect(panel().textContent).toContain('3,000 W');
    expect(panel().textContent).toContain('0:02 ago');
    expect(screen.queryByText(/needs the grid power in Measurements/)).toBeNull();
    // It follows the stream without a refresh control.
    fake.ws.last.sendState(stateFixture('sheddingBinding'));
    await tick();
    expect(panel().textContent).toContain('6,500 W');
    expect(panel().textContent).toContain('11 A');
  });

  it('scenario_option_off', async () => {
    const off = stateFixture('sheddingActive');
    off.shedding = { state: 'off', fallback: null, reason: null, power_limit_w: null, inputs: {} };
    await section({ ...stored, enabled: false }, off);
    expect(field('Enable load shedding').checked).toBe(false);
    expect(screen.queryByLabelText('Power limit (W or VA)')).toBeNull();
    expect(panel()).toBeNull();
    await fireEvent.click(field('Enable load shedding'));
    expect(field('Power limit (W or VA)').value).toBe('9000');
    // An edit made before turning the option off again is dropped, the stored value comes back.
    await fireEvent.input(field('Power limit (W or VA)'), { target: { value: '-5' } });
    await fireEvent.click(field('Enable load shedding'));
    expect(screen.queryByLabelText('Power limit (W or VA)')).toBeNull();
    await fireEvent.click(field('Enable load shedding'));
    expect(field('Power limit (W or VA)').value).toBe('9000');
  });

  it('promises no resume while a car waits for Start', async () => {
    const waiting = stateFixture('sheddingFallback');
    waiting.limits.permitted_ma = 0;
    waiting.limits.caps.load_shedding = 0;
    Object.assign(waiting.shedding!, { state: 'active', fallback: null, reason: null });
    waiting.closed_gates = ['below_minimum', 'manual_start'];
    await section(stored, waiting);
    expect(panel().textContent).toContain('Watching the house supply');
    expect(panel().textContent).not.toContain('resumes by itself');
  });

  describe.each(['en', 'fr'] as const)('the limit exceeded signal (%s)', lang => {
    const is = (a: string, b: string) => lang === 'en' ? a : b;
    const name = () => is('Limit exceeded signal', 'Signal de dépassement');
    const resumes = () => is('Paused: the limit exceeded signal. Resumes by itself.',
      'Charge en pause : signal de dépassement. Reprise automatique.');
    const signal = (cap: number, fallback: 'min' | null) => {
      const snapshot = stateFixture('sheddingFallback');
      snapshot.limits.permitted_ma = cap;
      snapshot.limits.caps.load_shedding = cap;
      Object.assign(snapshot.shedding, { state: fallback ? 'fallback' : 'active', fallback, reason: 'overrun_signal' });
      return snapshot;
    };
    async function shown(snapshot: Json) {
      setLang(lang);
      await section(stored, snapshot);
      return panel().textContent!.replace(/\s+/g, ' ');
    }

    it('takes the place of the state, beside the cap held at 6 A', async () => {
      const text = await shown(signal(6000, null));
      expect(panel().querySelector('strong')!.textContent).toBe(name());
      expect(text).toContain('6 A');
      expect(text).not.toContain(is('Watching the house supply', 'Nova surveille la consommation de la maison'));
      expect(text).not.toContain(is('Resumes', 'Reprise'));
    });

    it('is the cause of a pause without meter values, which resumes by itself', async () => {
      const text = await shown(signal(0, 'min'));
      expect(panel().querySelector('strong')!.textContent).toBe(name());
      expect(text).toContain(resumes());
      expect(text).not.toContain(is('Reason:', 'Cause :'));
      expect(text).not.toContain(is('Waiting for new ones', 'en attend de nouvelles'));
    });

    it('promises no resume before a start', async () => {
      const waiting = signal(0, null);
      waiting.closed_gates = ['below_minimum', 'manual_start'];
      const text = await shown(waiting);
      expect(panel().querySelector('strong')!.textContent).toBe(name());
      expect(text).not.toContain(resumes());
    });
  });

  it('asks for the installer password without a session', async () => {
    await open('#shedding', stateFixture('charging'));
    expect(screen.getByLabelText('Installer password')).toBeTruthy();
    expect(screen.queryByLabelText('Power limit (W or VA)')).toBeNull();
  });

  it('scenario_power_limit_without_a_power_topic', async () => {
    await section(stored, stateFixture('sheddingActive'), { grid_power_topic: '' });
    expect(screen.getByText(/The power limit needs the grid power in Measurements\./)).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Open Measurements' }).getAttribute('href')).toBe('#measurements');
  });

  it.each(['en', 'fr'] as const)('scenario_limit_typed_but_not_saved, then scenario_limit_saved (%s)', async lang => {
    setLang(lang);
    const is = (a: string, b: string) => lang === 'en' ? a : b;
    const text = () => document.querySelector('main')!.textContent!.replace(/\s+/g, ' ');
    const offered = () => screen.queryAllByRole('link').filter(link => ['#mqtt', '#measurements'].includes(link.getAttribute('href')!));
    fake.http.on('PUT', path, json(200, { ...stored, current_limit_ma: 45000 }));
    await section();
    expect(offered()).toHaveLength(0);
    const current = () => document.getElementById('shedding-current_limit_a') as HTMLInputElement;
    await fireEvent.input(current(), { target: { value: '45' } });
    expect(text()).toContain(is('The current limit needs “Current of the phase the charger is on” in Measurements.',
      'La limite de courant a besoin de « Courant de la phase où est branchée la borne » dans Mesures.'));
    expect(text()).toContain(is('Save first, then open Measurements. Charging pauses or drops to 6 A until the values arrive.',
      'Enregistrez d’abord, puis ouvrez Mesures. La charge se met en pause ou passe à 6 A jusqu’à l’arrivée des valeurs.'));
    expect(offered()).toHaveLength(0);
    await fireEvent.submit(current().form!);
    await advance(0);
    expect(offered().map(link => link.getAttribute('href'))).toEqual(['#measurements']);
    expect(text()).not.toContain(is('Save first', 'Enregistrez d’abord'));
  });

  it('gives no link to turn MQTT on while an edit is unsaved', async () => {
    await section(stored, stateFixture('sheddingActive'), { mqtt_state: 'disabled' });
    expect(screen.getByRole('link', { name: 'Open MQTT' })).toBeTruthy();
    await fireEvent.input(field('Power limit (W or VA)'), { target: { value: '8000' } });
    expect(screen.queryByRole('link', { name: 'Open MQTT' })).toBeNull();
    expect(document.querySelector('main')!.textContent).toContain('Save first, then turn MQTT on.');
  });

  it.each([[1, /^If your meter gives only amps\. 45 A main breaker: 45\.$/], [3, /^Car included\. 3 × 25 A main breaker: 25\.$/]] as const)(
    'scenario_current_limit_on_one_phase (%i)', async (phases, text) => {
      await section(stored, stateFixture('sheddingActive'), {}, phases);
      expect(document.getElementById(field('Current limit per phase (A)').getAttribute('aria-describedby')!)!.textContent).toMatch(text);
    });

  it('names the missing current as the Measurements row does on a single-phase unit', async () => {
    const snapshot = stateFixture('sheddingActive');
    snapshot.shedding.inputs = { grid_current_l1: { status: 'missing', value_milli: null, age_ms: null } };
    await section({ ...stored, power_limit_w: null, current_limit_ma: 45000 }, snapshot);
    expect(field('Current limit per phase (A)').value).toBe('45');
    expect(screen.getByText(/needs “Current of the phase the charger is on” in Measurements/)).toBeTruthy();
    expect(panel().querySelector('dt:last-of-type')!.textContent).toBe('Current of the phase the charger is on');
  });

  it('names all three currents on a three-phase unit, and says when MQTT is off', async () => {
    await section({ ...stored, current_limit_ma: 45000 }, stateFixture('sheddingActive'), { mqtt_state: 'disabled', grid_current_l1_topic: 'm/l1' }, 3);
    expect(screen.getByText(/needs the L1, L2 and L3 currents in Measurements/)).toBeTruthy();
    expect(screen.getByText(/MQTT is off, so Nova receives no values over MQTT\./)).toBeTruthy();
  });

  it('shows the unit’s value, not the draft, when another client stores the settings', async () => {
    fake.http.on('GET', path, json(200, stored), json(200, { ...stored, power_limit_w: 8000 }));
    await section();
    await fireEvent.input(field('Power limit (W or VA)'), { target: { value: '7000' } });
    const next = stateFixture('sheddingActive');
    next.installer.shedding_rev = 1;
    fake.ws.last.sendState(next);
    await advance(0);
    expect(fake.http.sent('GET', path)).toHaveLength(2);
    expect(screen.getByText('Changed on the charger: 8,000')).toBeTruthy();
    expect(field('Power limit (W or VA)').value).toBe('7000');
    await fireEvent.click(screen.getByRole('button', { name: 'Use the charger’s value: Power limit (W or VA)' }));
    expect(field('Power limit (W or VA)').value).toBe('8000');
  });

  it.each([
    [409, 'image_not_confirmed', 'Not possible until this firmware is confirmed. Try again in a few minutes. If it is still refused, restart Nova.'],
    [503, 'storage_error', 'Could not save. The old settings still apply.'],
    [503, 'busy', 'Nova is busy. Try saving again in a moment.'],
  ])('keeps the edits after %i %s', async (status, code, message) => {
    fake.http.on('PUT', path, apiError(status as number, code as string));
    await section();
    await fireEvent.input(field('Power limit (W or VA)'), { target: { value: '8000' } });
    await fireEvent.submit(field('Power limit (W or VA)').form!);
    await advance(0);
    expect(screen.getByText(message as string)).toBeTruthy();
    expect(field('Power limit (W or VA)').value).toBe('8000');
  });

  // As the other installer forms: the section closes with the session, and the edits with it.
  it('asks for the password again after a 401', async () => {
    fake.http.on('PUT', path, apiError(401, 'unauthorized'));
    await section();
    await fireEvent.submit(field('Power limit (W or VA)').form!);
    await advance(0);
    expect(screen.getByLabelText('Installer password')).toBeTruthy();
    expect(screen.queryByLabelText('Power limit (W or VA)')).toBeNull();
  });

  it.each([
    ['Power limit (W or VA)', '-5'],
    ['Current limit per phase (A)', '-1'],
    [delayLabel, ''],
    ['Wait before raising the current (seconds)', '-1'],
  ])('refuses %s = "%s" on the field, without a request', async (label, value) => {
    await section();
    await fireEvent.input(field(label), { target: { value } });
    await fireEvent.submit(field(label).form!);
    await advance(0);
    const input = field(label);
    expect(input.min).toBe('0');
    expect(input.getAttribute('aria-invalid')).toBe('true');
    expect(input.getAttribute('aria-describedby')).toContain(input.id + '-error');
    expect(document.getElementById(input.id + '-error')!.textContent).toBe('Enter a number that is 0 or more.');
    expect(document.activeElement).toBe(input);
    expect(fake.http.sent('PUT', path)).toHaveLength(0);
  });

  it('sends the whole document, amperes as milliamperes', async () => {
    fake.http.on('PUT', path, json(200, { ...stored, current_limit_ma: 45000 }));
    await section();
    await fireEvent.input(field('Current limit per phase (A)'), { target: { value: '45' } });
    await fireEvent.submit(field('Power limit (W or VA)').form!);
    await advance(0);
    expect(JSON.parse(fake.http.sent('PUT', path)[0]!.body!)).toEqual({ ...stored, current_limit_ma: 45000 });
    expect(screen.getByText('Saved and applied.')).toBeTruthy();
  });

  it('scenario_refused_by_validation', async () => {
    fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'refresh_delay_s', min: 5, max: 600 }));
    await section();
    await fireEvent.input(field('Power limit (W or VA)'), { target: { value: '8000' } });
    await fireEvent.input(field(delayLabel), { target: { value: '2' } });
    await fireEvent.submit(field('Power limit (W or VA)').form!);
    await advance(0);
    const delay = field(delayLabel);
    expect(delay.getAttribute('aria-invalid')).toBe('true');
    expect(document.getElementById('shedding-refresh_delay_s-error')!.textContent).toBe('Enter a number from 5 to 600.');
    expect(delay.value).toBe('2');
    expect(field('Power limit (W or VA)').value).toBe('8000');
    expect(field('Power limit (W or VA)').getAttribute('aria-invalid')).toBe('false');
  });

  it('explains a save with no limit, and one before the installer limits', async () => {
    fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'power_limit_w', min: 1000, max: 500000 }),
      apiError(409, 'limits_not_set'));
    await section();
    await fireEvent.input(field('Power limit (W or VA)'), { target: { value: '' } });
    await fireEvent.submit(field('Power limit (W or VA)').form!);
    await advance(0);
    expect(screen.getByText('Set a power limit or a current limit, or turn load shedding off.')).toBeTruthy();
    await fireEvent.submit(field('Power limit (W or VA)').form!);
    await advance(0);
    expect(screen.getByText(/Save the charger’s maximum current and number of phases first\./)).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Open Electrical installation' })).toBeTruthy();
  });

  it('scenario_meter_data_too_old', async () => {
    await section(stored, stateFixture('sheddingFallback'));
    expect(panel().textContent).toContain('Reason: the meter has not sent a recent value.');
    expect(panel().textContent).toContain('Charging is paused until the meter sends values again, then resumes by itself.');
    expect(panel().textContent).toContain('1:10 ago');
    expect(panel().textContent).toContain('Too old');
  });

  it('scenario_waiting_for_readings', async () => {
    const snapshot = stateFixture('sheddingFallback');
    snapshot.shedding.reason = 'waiting_readings';
    snapshot.shedding.inputs.grid_power.status = 'waiting';
    await section(stored, snapshot);
    expect(panel().textContent).toContain('Reason: Nova is waiting for a second meter reading.');
    expect(panel().textContent).toContain('Charging resumes by itself once the second meter reading arrives.');
  });

  it.each(['mode off', 'user_pause'])('promises no resume in the panel while held by %s', async held => {
    const snapshot = stateFixture('sheddingFallback');
    if (held === 'mode off') snapshot.mode = 'off';
    else snapshot.status.paused_by = held;
    await section(stored, snapshot);
    expect(panel().textContent).toContain('Once there is room, press Resume');
    expect(panel().textContent).not.toContain('resumes by itself');
  });

  it('asks for the limits at once when Nova cannot read them', async () => {
    await section(stored, stateFixture('sheddingActive'), {}, null);
    expect(screen.getByText(/Save the charger’s maximum current and number of phases first\./)).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Open Electrical installation' }).getAttribute('href')).toBe('#electrical');
    expect(fake.http.sent('PUT', path)).toHaveLength(0);
  });

  it('keeps working with a state from before load shedding', async () => {
    const snapshot = stateFixture('charging');
    delete snapshot.shedding;
    delete snapshot.limits.caps.load_shedding;
    delete snapshot.installer.shedding_rev;
    await section(stored, snapshot);
    expect(field('Power limit (W or VA)').value).toBe('9000');
    expect(panel()).toBeNull();
  });
});

describe('Charge screen', () => {
  async function showDetails() {
    // jsdom has no modal dialogs.
    Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: () => {} });
    onTestFinished(() => { Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal'); });
    await fireEvent.click(screen.getByRole('button', { name: 'Details' }));
  }

  const banner = () => document.querySelector('.banner')!.textContent!;
  const paused = (cap: number, shedding: Json) => {
    const snapshot = stateFixture('sheddingFallback');
    snapshot.limits.permitted_ma = cap;
    snapshot.limits.caps.load_shedding = cap;
    Object.assign(snapshot.shedding, shedding);
    return snapshot;
  };

  it('scenario_limited_by_shedding', async () => {
    await open('#charge', stateFixture('sheddingBinding'));
    expect(banner()).toContain('Reduced to 11 A to protect the house supply.');
    await showDetails();
    expect(screen.getByText('Load shedding').parentElement!.textContent).toContain('11 A');
  });

  it('scenario_paused_for_lack_of_room', async () => {
    await open('#charge', paused(4000, { state: 'active', fallback: null, reason: null }));
    expect(banner()).toContain('Paused: the house uses too much. Resumes by itself.');
    expect(screen.queryByText(en['charge.gate.below_minimum'])).toBeNull();
    expect(document.querySelector('.banner-count')).toBeNull();
    // Nothing is allowed while paused; the details keep the real cap.
    expect(document.querySelector('.maximum strong')!.textContent).toBe('0 A');
    await showDetails();
    expect(screen.getByText('Room left').parentElement!.textContent).toContain('4 A');
  });

  it('scenario_paused_in_the_6_a_fallback', async () => {
    await open('#charge', paused(4000, { fallback: 'min' }));
    expect(banner()).toContain('Paused: the last meter values left no room for the car. Waiting for new ones.');
  });

  it('scenario_paused_by_the_fallback', async () => {
    await open('#charge', stateFixture('sheddingFallback'));
    expect(banner()).toContain('Paused: the meter has not sent a recent value. Resumes by itself.');
    expect(screen.getAllByText(en['charge.gate.load_shedding']).length).toBeGreaterThan(0);
    expect(screen.queryByText(en['charge.gate.below_minimum'])).toBeNull();
  });

  it('charges at 6 A in the min fallback and says why', async () => {
    await open('#charge', paused(6000, { fallback: 'min' }));
    expect(banner()).toContain('Limited to 6 A: the meter has not sent a recent value.');
    const charging = paused(6000, { fallback: 'min' });
    charging.status = { kind: 'charging', paused_by: null, fault_state: null };
    fake.ws.last.sendState(charging);
    await tick();
    expect(banner()).toContain('Charging at 6 A: the meter has not sent a recent value.');
  });

  it('does not promise a resume when an installer must act, or the user paused', async () => {
    await open('#charge', paused(0, { reason: 'settings_unreadable' }));
    expect(banner()).toContain('the load shedding settings were lost. An installer must fix it: open Settings, Load shedding.');
    const held = paused(0, {});
    held.status.paused_by = 'user_pause';
    fake.ws.last.sendState(held);
    await tick();
    expect(banner()).toContain('Cannot charge now:');
    expect(banner()).not.toContain('Resumes');
  });

  describe.each(['en', 'fr'] as const)('the limit exceeded signal (%s)', lang => {
    const is = (a: string, b: string) => lang === 'en' ? a : b;
    const spaced = () => banner().replace(/\s+/g, ' ');
const signal = (cap: number, fallback: 'min' | null) =>
      paused(cap, { state: fallback ? 'fallback' : 'active', fallback, reason: 'overrun_signal' });
    beforeEach(() => setLang(lang));

    it.each([null, 'min'] as const)('names it during a reduction and a pause (fallback %s)', async fallback => {
      const reduced = signal(6000, fallback);
      reduced.status = { kind: 'charging', paused_by: null, fault_state: null };
      await open('#charge', reduced);
      expect(spaced()).toContain(is('Charging at 6 A: the limit exceeded signal.', 'Charge à 6 A : signal de dépassement.'));
      fake.ws.last.sendState(signal(0, fallback));
      await tick();
      expect(spaced()).toContain(is('Paused: the limit exceeded signal. Resumes by itself.',
        'Charge en pause : signal de dépassement. Reprise automatique.'));
    });

    it('promises no resume before a start, and offers Start', async () => {
      const waiting = signal(0, 'min');
      waiting.closed_gates = ['below_minimum', 'manual_start'];
      waiting.vehicle_connected = true;
      waiting.status = { kind: 'connected', paused_by: 'gate', fault_state: null };
      await open('#charge', waiting);
      expect(spaced()).toContain(is('Cannot charge now: the limit exceeded signal.', 'Charge impossible pour l’instant : signal de dépassement.'));
      expect(spaced()).not.toContain(is('Resumes', 'Reprise'));
      expect(document.querySelector('.main-action')!.textContent).toContain(t('boost.start'));
    });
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
