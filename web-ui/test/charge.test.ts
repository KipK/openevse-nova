import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import en from '../src/locales/en.json';
import fr from '../src/locales/fr.json';
import App from '../src/App.svelte';
import { formatDuration } from '../src/lib/charge';
import { setLang, t } from '../src/lib/i18n.svelte';
import { apiError, fixtures, installFakeApi, json, stateFixture, type FakeApi } from './fake';

const STATE = '/api/v1/state';
const path = (kind: string) => `/api/v1/commands/${kind}`;
const accepted = () => json(200, { settings_rev: 9 });
const advance = vi.advanceTimersByTimeAsync;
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
  await advance(0);
  fake.uninstall();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

async function start(name: string, boot = name) {
  fake.http.on('GET', STATE, json(200, stateFixture(boot)));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  await send(name);
}

async function send(name: string, change?: (snapshot: ReturnType<typeof stateFixture>) => void) {
  const snapshot = stateFixture(name);
  change?.(snapshot);
  fake.ws.last.sendState(snapshot);
  await tick();
  return snapshot;
}

function fact(label: string) {
  return screen.getByText(label).closest('.tile')!;
}

function allowed() { return screen.getByText('Allowed maximum').closest('.allowed')!; }
function main() { return document.querySelector<HTMLButtonElement>('.main-action'); }
function button(name: string) { return screen.getByRole<HTMLButtonElement>('button', { name }); }

describe('6.1 Charge layout', () => {
  it('scenario_cable_limit_below_the_user_limit', async () => {
    await start('cableLimited');
    expect(document.querySelector('.banner')?.textContent).toContain('The cable limits charging to 13 A.');
    expect(allowed().textContent).toContain('13 A');
    expect(allowed().classList.contains('neutral')).toBe(true);
    expect(allowed().querySelector('.gauge > div')?.getAttribute('style')).toContain('81.25%');
    expect(screen.getByText('Chosen limit').parentElement?.textContent).toContain('16 A');
    expect(button('Details').getAttribute('aria-haspopup')).toBe('dialog');
  });

  it('scenario_fault_after_a_session', async () => {
    await start('charging');
    for (const name of ['charging', 'paused_user_pause', 'modeOff', 'fault']) {
      await send(name, snapshot => {
        Object.assign(snapshot.energy, { session_wh: 12400, session_charge_time_s: 6120 });
      });
      expect(fact('Session energy').textContent).toContain('12.4 kWh');
      expect(fact('Charging time').querySelector('dd')?.textContent).toBe('1:42:00');
      expect(fact('Charging time').querySelector('.age')).toBeNull();
    }
  });

  it('scenario_long_session', async () => {
    await start('charging');
    await send('charging', snapshot => { snapshot.energy.session_charge_time_s = 6120; });
    expect(fact('Charging time').textContent).toContain('1:42:00');
    await advance(2000);
    expect(fact('Charging time').textContent).toContain('1:42:02');
    await send('charging', snapshot => { snapshot.energy.session_charge_time_s = 67; });
    expect(fact('Charging time').textContent).toContain('1:07');
    expect([0, 3599, 3600].map(formatDuration)).toEqual(['0:00', '59:59', '1:00:00']);
  });

  it('scenario_fault_in_mode_normal', async () => {
    await start('fault');
    expect(button('Normal').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByRole('heading', { name: 'Charger fault' })).toBeTruthy();
    expect(screen.getByText('Diode check failed (code 5)')).toBeTruthy();
    expect(allowed().classList.contains('neutral')).toBe(true);
    expect(document.querySelector('.banner')?.classList.contains('fault')).toBe(true);
  });

  it('scenario_unplugged_with_a_16_a_user_limit', async () => {
    await start('status_disconnected');
    await send('status_disconnected', snapshot => {
      Object.assign(snapshot.limits, { user_limit_ma: 16000, permitted_ma: 16000, installer_max_ma: 32000, binding: 'user' });
    });
    expect(allowed().textContent).toContain('16 A');
    expect(allowed().textContent).not.toContain('32 A');
    expect(document.querySelector('.banner')?.classList.contains('success')).toBe(true);
  });

  it('scenario_vehicle_shown_in_every_state', async () => {
    await start('paused_user_pause');
    const badge = () => document.querySelector('.status-card .plug')?.textContent ?? null;
    for (const [name, change, expected] of [
      ['paused_user_pause', { vehicle_connected: true }, 'Plugged in'],
      ['paused_user_pause', { vehicle_connected: false }, 'Unplugged'],
      ['paused_user_pause', { vehicle_connected: true, mode: 'off' }, 'Plugged in'],
      ['paused_user_pause', { vehicle_connected: null }, null],
      ['charging', {}, 'Plugged in'],
      ['status_disconnected', {}, null],
    ] as const) {
      await send(name, snapshot => { Object.assign(snapshot, change); });
      expect(badge(), `${name} ${JSON.stringify(change)}`).toBe(expected);
    }
    await send('link_down');
    expect(badge()).toBeNull();
  });

  it('keeps the binding reason first and counts the remaining notices', async () => {
    await start('cableLimited');
    await send('cableLimited', snapshot => { snapshot.warnings = ['clock_jump', 'last_update_failed']; });
    const banner = document.querySelector('.banner')!;
    expect(banner.textContent).toContain('The cable limits charging to 13 A.');
    expect(banner.textContent).toContain('+2');
    expect(banner.classList.contains('warning')).toBe(true);
  });
});

describe('6.2 D5 main action rows', () => {
  it('scenario_during_the_switch_off', async () => {
    await start('vehicle_waking');
    expect(screen.getByText('Waking the car…')).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Charging paused' })).toBeTruthy();
    fake.http.on('POST', path('pause'), accepted());
    await fireEvent.click(button('Pause'));
    await advance(0);
    expect(fake.http.sent('POST', path('pause'))).toHaveLength(1);
    await send('paused_user_pause');
    expect(screen.queryByText('Waking the car…')).toBeNull();
    expect(button('Resume').disabled).toBe(false);
  });

  it('scenario_given_up', async () => {
    await start('vehicle_no_answer');
    expect(screen.getByRole('heading', { name: 'Vehicle connected' })).toBeTruthy();
    expect(screen.getByText('The car asks for no current: it may be full, asleep or on its own timer.')).toBeTruthy();
    expect(document.querySelector('.status-card.fault')).toBeNull();
    await send('charging');
    expect(screen.queryByText(/asks for no current/)).toBeNull();
  });

  it('scenario_short_charge', async () => {
    await start('vehicle_short');
    expect(allowed().textContent).toContain('8 A');
    expect(screen.getByText('Short charge at plug-in, at up to 8 A.')).toBeTruthy();
    expect(document.querySelector('.banner strong')).toBeNull();
    expect(main()?.textContent).toContain('Pause');
  });

  it('mode Off while charging shows noninteractive Stopping…', async () => {
    await start('charging');
    await send('charging', snapshot => { snapshot.mode = 'off'; });
    expect(screen.getByText('Stopping…').closest('button, a, [role=button]')).toBeNull();
    expect(main()).toBeNull();
    expect(button('Off').getAttribute('aria-pressed')).toBe('true');
    expect(allowed().classList.contains('neutral')).toBe(true);
  });

  it('the Off segment waits for stream selection and clears after stopping is confirmed', async () => {
    await start('charging');
    fake.http.on('POST', path('mode'), accepted());
    await fireEvent.click(button('Off'));
    await advance(0);
    const requests = fake.http.sent('POST', path('mode'));
    expect(requests).toHaveLength(1);
    expect(JSON.parse(requests[0]!.body!)).toEqual({ mode: 'off' });
    expect(button('Normal').getAttribute('aria-pressed')).toBe('true');
    expect(button('Off').getAttribute('aria-pressed')).toBe('false');
    expect(screen.getByText('In progress…')).toBeTruthy();

    await send('charging', snapshot => {
      snapshot.mode = 'off';
      snapshot.settings_rev = 9;
    });
    expect(button('Off').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByText('Stopping…').closest('button')).toBeNull();
    expect(screen.getByText('In progress…')).toBeTruthy();

    await send('modeOff', snapshot => { snapshot.settings_rev = 9; });
    expect(screen.queryByText('Stopping…')).toBeNull();
    expect(screen.queryByText('In progress…')).toBeNull();
    expect(button('Switch back to Normal').disabled).toBe(false);
  });

  it('the Off of lost settings can be pressed, and is confirmed without a new state', async () => {
    await start('modeOff');
    expect(button('Off').disabled).toBe(true);
    const held = await send('modeOff', snapshot => { snapshot.warnings = ['user_settings_lost']; });
    fake.http.on('POST', path('mode'), json(200, { settings_rev: held.settings_rev }));
    expect(button('Off').disabled).toBe(false);
    await fireEvent.click(button('Off'));
    expect(screen.getByText('In progress…')).toBeTruthy();
    await advance(0);
    expect(fake.http.sent('POST', path('mode')).map(({ body }) => JSON.parse(body!))).toEqual([{ mode: 'off' }]);
    expect(screen.queryByText('In progress…')).toBeNull();
    await advance(6000);
    expect(screen.queryByText(t('command.not_confirmed'))).toBeNull();
    // The mode in force is otherwise nothing to choose.
    await send('charging', snapshot => { snapshot.warnings = ['user_settings_lost']; });
    expect(button('Normal').disabled).toBe(true);
  });

  it('mode Off sends Normal through the mode control', async () => {
    await start('modeOff');
    fake.http.on('POST', path('mode'), accepted());
    await fireEvent.click(button('Switch back to Normal'));
    await advance(0);
    const requests = fake.http.sent('POST', path('mode'));
    expect(requests).toHaveLength(1);
    expect(JSON.parse(requests[0]!.body!)).toEqual({ mode: 'normal' });
    expect(button('Normal').disabled).toBe(true);
    expect(screen.getByText('In progress…')).toBeTruthy();
    await send('charging', snapshot => { snapshot.settings_rev = 9; });
    expect(button('Normal').getAttribute('aria-pressed')).toBe('true');
    expect(screen.queryByText('In progress…')).toBeNull();
  });

  it('requested run with a vehicle sends Pause and awaits confirmation', async () => {
    await start('charging');
    fake.http.on('POST', path('pause'), accepted());
    await fireEvent.click(button('Pause'));
    expect(button('Pause').disabled).toBe(true);
    expect(screen.getByText('In progress…')).toBeTruthy();
    await advance(0);
    await send('paused_user_pause');
    expect(button('Resume').disabled).toBe(false);
    expect(screen.queryByText('In progress…')).toBeNull();
    expect(fake.http.sent('POST', path('pause'))).toHaveLength(1);
  });

  it('a user pause sends Resume and names no author', async () => {
    await start('paused_user_pause');
    expect(screen.getByText('Paused. Press Resume to charge.')).toBeTruthy();
    fake.http.on('POST', path('resume'), accepted());
    await fireEvent.click(button('Resume'));
    await advance(0);
    expect(fake.http.sent('POST', path('resume'))).toHaveLength(1);
  });

  it('scenario_automatic_resume_pending', async () => {
    await start('paused_min_off_time');
    expect(screen.getByText('Resumes in 0:42')).toBeTruthy();
    expect(fact('Charging time').querySelector('dd')?.textContent).toMatch(/\d+:\d\d/);
    fake.http.on('POST', path('pause'), accepted());
    await fireEvent.click(button('Stay paused'));
    await advance(0);
    expect(fake.http.sent('POST', path('pause'))).toHaveLength(1);
    expect(button('Stay paused').disabled).toBe(true);
    await send('paused_user_pause');
    expect(button('Resume').disabled).toBe(false);
  });

  it('gate dwell counts down and Stay paused sends Pause', async () => {
    await start('paused_gate_dwell');
    await advance(2000);
    expect(screen.getByText('Resumes in 0:28')).toBeTruthy();
    fake.http.on('POST', path('pause'), accepted());
    await fireEvent.click(button('Stay paused'));
    await advance(0);
    expect(fake.http.sent('POST', path('pause'))).toHaveLength(1);
  });

  it.each([
    ['paused_gate', 'Below the minimum charging current'],
    ['status_disabled', 'Charger disabled'],
    ['fault', 'Charger fault'],
    ['status_disconnected', 'No vehicle connected'],
  ])('%s hides the main action and shows its reason', async (name, reason) => {
    await start(name);
    expect(main()).toBeNull();
    expect(document.querySelector('.status-card')?.textContent).toContain(reason);
  });

  it('scenario_second_viewer_during_an_update', async () => {
    await start('paused_gate');
    await send('paused_gate', snapshot => { snapshot.closed_gates = ['firmware_update']; });
    expect(main()).toBeNull();
    expect(document.querySelector('.status-card')?.textContent).toContain('Firmware update in progress');
    expect(document.body.textContent).not.toContain('Charging is currently blocked.');
  });

  it('no state renders a clickable placeholder', async () => {
    fake.http.on('GET', '/api/v1/schedule', apiError(503, 'busy'));
    await start('charging');
    const actions = ['Normal', 'Off', 'Pause', 'Resume', 'Stay paused', 'Switch back to Normal', 'Details',
      'Resume without limit', 'Permanent', 'Temporary', 'This charge', 'Decrease: Current', 'Increase: Current', 'Apply limit', 'Charging limit',
      'Solar', 'Scheduled', 'Boost'];
    for (const [name, snapshot] of Object.entries(fixtures.states)) {
      if (snapshot.installer.pin_status === 'unclaimed' || snapshot.installer.commissioned === false) continue;
      await send(name);
      expect(screen.queryByRole('button', { name: /^(—|Stopping…)$/ })).toBeNull();
      expect(within(screen.getByRole('main')).queryByRole('link')).toBeNull();
      for (const enabled of screen.getAllByRole<HTMLButtonElement>('button').filter(button => !button.disabled)) {
        const said = enabled.getAttribute('aria-label') ?? enabled.textContent?.trim();
        if (!said?.startsWith('Stop the Boost')) expect(actions).toContain(said);
      }
    }
  });

  it('reports the resume retry countdown through the runner', async () => {
    await start('paused_user_pause');
    fake.http.on('POST', path('resume'), apiError(409, 'too_soon', { retry_after_s: 42 }));
    await fireEvent.click(button('Resume'));
    await advance(0);
    expect(button('Resume').disabled).toBe(true);
    expect(screen.getByText('Try again in 0:42.')).toBeTruthy();
    await advance(1000);
    expect(screen.getByText('Try again in 0:41.')).toBeTruthy();
    expect(fake.http.sent('POST', path('resume'))).toHaveLength(1);
  });
});

describe('D3 Charge health layers', () => {
  it.each([
    ['link_down', 'Charging controller not responding'],
    ['link_unsupported', 'Charging controller not supported'],
    ['stalled', 'Nova is not updating charger data'],
    ['link_syncing', 'Connecting to the controller…'],
  ])('%s hides every current figure and disables commands', async (name, title) => {
    await start(name);
    expect(screen.getByRole('heading', { name: title })).toBeTruthy();
    expect(document.querySelector('.allowed')).toBeNull();
    expect(document.querySelector('.hero')?.classList.contains('bare')).toBe(true);
    expect(document.body.textContent).not.toMatch(/\d\s*(?:A|kW)(?!h)\b/);
    expect(button('Off').disabled).toBe(true);
    expect(document.querySelector('.browser-strip')).toBeNull();
    if (name === 'link_down') {
      expect(screen.getByText('Nova can neither measure nor control charging.')).toBeTruthy();
    }
    // Nova's own session figures stay visible in every layer, without an age.
    expect(fact('Session energy').textContent).toContain('5.3 kWh');
    expect(fact('Session energy').querySelector('.age')).toBeNull();
  });

  it.each(['link_down', 'link_unsupported', 'stalled', 'link_syncing'])(
    'renders no empty hero figures when %s, only the status block', async name => {
      await start(name);
      for (const label of ['Allowed maximum', 'Chosen limit', 'Power']) expect(screen.queryByText(label)).toBeNull();
      expect(document.querySelector('.hero .status-card')).toBeTruthy();
    });

  it('keeps the three hero labels while charging', async () => {
    await start('charging');
    for (const label of ['Allowed maximum', 'Chosen limit', 'Power']) expect(screen.getAllByText(label).length).toBeGreaterThan(0);
    expect(document.querySelector('.hero')?.classList.contains('bare')).toBe(false);
  });

  it('scenario_stale_current greys the power and the current and shows no live power', async () => {
    await start('charging');
    await send('charging', snapshot => {
      Object.assign(snapshot.measurements.current_ma, { stale: true, age_ms: 20000 });
      Object.assign(snapshot.measurements.power_w, { stale: true, age_ms: 20000 });
    });
    expect(fact('Power').classList.contains('old')).toBe(true);
    expect(fact('Power').textContent).toMatch(/15\.8 A.*0:20 old/);
    expect(document.querySelector('.live-charge')).toBeNull();
    expect(fact('Charging time').classList.contains('old')).toBe(false);
  });

  it('scenario_power_and_energy, one decimal at most and the current with the power', async () => {
    await start('charging');
    await send('charging', snapshot => {
      snapshot.measurements.power_w.value = 7286;
      snapshot.measurements.current_ma.value = 31680;
      snapshot.energy.session_wh = 7857;
      snapshot.limits.permitted_ma = 16000;
    });
    expect(fact('Power').querySelector('dd')?.textContent).toMatch(/^\s*7\.3\s*kW\s*31\.7 A\s*$/);
    expect(fact('Session energy').textContent).toContain('7.9 kWh');
    expect(document.querySelector('.maximum strong')?.textContent).toBe('16 A');
    // "kW" says it on screen: the word is for screen readers only.
    expect(fact('Power').querySelector('dt')?.classList.contains('sr-only')).toBe(true);
    await send('charging', snapshot => { snapshot.measurements.current_ma = null; });
    expect(fact('Power').querySelector('small')).toBeNull();
  });

  it('scenario_three_phase_charge shows the power of the meter, not current times voltage', async () => {
    await start('charging');
    await send('charging', snapshot => {
      snapshot.measurements.current_ma.value = 16000;
      snapshot.measurements.voltage_mv.value = 230000;
      snapshot.measurements.power_w.value = 11040;
    });
    expect(fact('Power').querySelector('dd')?.textContent).toMatch(/^\s*11\s*kW\s*16 A/);
    expect(document.body.textContent).not.toMatch(/3\.7\s*kW/);
  });

  it('scenario_after_unplug keeps the session figures until the next plug-in', async () => {
    await start('charging');
    await send('status_disconnected', snapshot => {
      Object.assign(snapshot.energy, { session_wh: 12400, session_charge_time_s: 6120, session_open: false });
    });
    expect(fact('Session energy').textContent).toContain('12.4 kWh');
    expect(fact('Charging time').querySelector('dd')?.textContent).toBe('1:42:00');
    await advance(3000);
    expect(fact('Charging time').querySelector('dd')?.textContent).toBe('1:42:00');
  });

  it('holds a greyscale boot snapshot until the first stream state', async () => {
    fake.http.on('GET', STATE, json(200, stateFixture('charging')));
    render(App);
    await advance(0);
    expect(main()?.disabled).toBe(true);
    expect(fact('Charging time').classList.contains('old')).toBe(true);
    expect(screen.getByText(/As of/)).toBeTruthy();
    fake.ws.last.accept();
    await send('charging');
    expect(main()?.disabled).toBe(false);
    expect(fact('Charging time').classList.contains('old')).toBe(false);
    expect(fact('Power').querySelector('dd')?.textContent).toMatch(/3\.7\s*kW/);
  });

  it('shows browser loss, retry time and last data, then resyncs', async () => {
    await start('charging');
    await advance(5001);
    fake.ws.last.serverClose();
    await advance(0);
    expect(document.querySelector('.browser-strip')?.textContent).toContain('No connection to the charger.');
    expect(document.querySelector('.browser-strip')?.textContent).toContain('As of');
    expect(screen.getByRole('heading', { name: 'Charging now' })).toBeTruthy();
    expect(main()?.disabled).toBe(true);
    expect(allowed().classList.contains('old')).toBe(true);
    expect(allowed().querySelector('.gauge')).toBeNull();
    // The first immediate attempt fails after the recent HTTP window, so it remains a browser loss.
    fake.ws.last.refuse();
    await tick();
    expect(document.querySelector('.browser-strip')?.textContent).toContain('Next attempt in');
    const duration = fact('Charging time').textContent;
    await advance(2000);
    expect(fact('Charging time').textContent).toBe(duration);
    fake.ws.last.accept();
    await send('paused_user_pause');
    expect(document.querySelector('.browser-strip')).toBeNull();
    expect(button('Resume').disabled).toBe(false);
  });

  it('disables the main command on a controller-link failure with an actionable snapshot', async () => {
    await start('charging');
    await send('charging', snapshot => { snapshot.link = 'down'; });
    expect(button('Pause').disabled).toBe(true);
    expect(screen.queryByText(/\d\s*A$/)).toBeNull();
    await fireEvent.click(button('Pause'));
    expect(fake.http.sent('POST', path('pause'))).toHaveLength(0);
  });

  it('identifies a refused stream even though Nova answered the boot request', async () => {
    fake.http.on('GET', STATE, json(200, stateFixture('charging')));
    render(App);
    await advance(0);
    fake.ws.last.refuse();
    await tick();
    expect(document.querySelector('.browser-strip')?.textContent).toContain('The charger refused the live connection.');
    expect(main()?.disabled).toBe(true);
  });
});

describe('6.3 Charge limit editor', () => {
  function range() { return screen.getByRole<HTMLInputElement>('slider', { name: 'Current' }); }
  function changeLimit(value: number) {
    return fireEvent.input(range(), { target: { value: String(value) } });
  }
  function limits(snapshot: ReturnType<typeof stateFixture>, max: number, permanent: number) {
    Object.assign(snapshot.limits, { installer_max_ma: max, permanent_ma: permanent, user_limit_ma: permanent });
  }

  it('scenario_lower_the_limit_during_a_charge', async () => {
    await start('charging');
    fake.http.on('POST', path('permanent-limit'), accepted());
    await changeLimit(10);
    await fireEvent.click(button('Apply limit'));
    await advance(0);
    const requests = fake.http.sent('POST', path('permanent-limit'));
    expect(requests).toHaveLength(1);
    expect(JSON.parse(requests[0]!.body!)).toEqual({ limit_ma: 10000 });
    expect(screen.getByText('In progress…')).toBeTruthy();
    await send('charging');
    expect(screen.getByText('In progress…')).toBeTruthy();
    await send('charging', snapshot => {
      snapshot.settings_rev = 9;
      limits(snapshot, 32000, 10000);
    });
    expect(screen.queryByText('In progress…')).toBeNull();
    await changeLimit(11);
    await send('charging', snapshot => limits(snapshot, 32000, 14000));
    expect(range().value).toBe('11');
  });

  it('scenario_clock_not_set', async () => {
    await start('charging');
    await send('charging', snapshot => { snapshot.clock.state = 'unset'; });
    expect(button('Temporary').disabled).toBe(true);
    expect(screen.getByText('Set the charger clock first.')).toBeTruthy();
    expect(screen.queryByRole('slider', { name: 'Duration' })).toBeNull();
  });

  it('preserves a draft across stream changes and clamps it if the maximum falls', async () => {
    await start('charging');
    await changeLimit(18);
    await send('charging', snapshot => limits(snapshot, 25000, 15000));
    expect(range().value).toBe('18');
    await send('charging', snapshot => limits(snapshot, 16000, 14000));
    expect(range().value).toBe('16');
    expect(screen.getByText(/draft has been reduced/)).toBeTruthy();
  });

  it('resets the draft to the state and shows bounds after a 422', async () => {
    await start('charging');
    fake.http.on('POST', path('permanent-limit'), apiError(422, 'limit_out_of_range', { min_ma: 6000, max_ma: 12000 }));
    await changeLimit(10);
    await fireEvent.click(button('Apply limit'));
    await advance(0);
    expect(screen.getByText('Choose a current between 6 A and 12 A.')).toBeTruthy();
    expect(range().value).toBe('16');
    await changeLimit(11);
    await send('charging', snapshot => limits(snapshot, 32000, 14000));
    expect(range().value).toBe('11');
    await send('link_down');
    expect(screen.queryByText(/Choose a current between/)).toBeNull();
    expect(document.body.textContent).not.toMatch(/\d\s*A\b/);
  });

  it('hides the allowed-maximum mark and slider values after a controller link loss', async () => {
    await start('cableLimited');
    expect(document.querySelector('.allowed-mark')).toBeTruthy();
    await send('link_down');
    expect(document.querySelector('.allowed-mark')).toBeNull();
    expect(screen.queryByRole('slider')).toBeNull();
    expect(document.body.textContent).not.toMatch(/\d\s*A\b/);
  });

  it('keeps the ampere draft when choosing and applying a temporary limit', async () => {
    await start('charging');
    fake.http.on('POST', path('temporary-limit'), accepted());
    await changeLimit(11);
    await fireEvent.click(button('Temporary'));
    expect(range().value).toBe('11');
    expect(button('This charge').disabled).toBe(false);
    const duration = screen.getByRole<HTMLInputElement>('slider', { name: 'Duration' });
    await fireEvent.input(duration, { target: { value: duration.max } });
    expect(duration.getAttribute('aria-valuetext')).toBe('24 h');
    await fireEvent.click(button('Apply limit'));
    await advance(0);
    const requests = fake.http.sent('POST', path('temporary-limit'));
    expect(requests).toHaveLength(1);
    expect(JSON.parse(requests[0]!.body!)).toEqual({ limit_ma: 11000, duration_s: 86400 });
  });

  it('handles a single allowable step and an unconfigured installation', async () => {
    await start('charging');
    await send('charging', snapshot => limits(snapshot, 6000, 6000));
    expect(range().min).toBe('6');
    expect(range().max).toBe('6');
    expect(range().value).toBe('6');
    expect(range().disabled).toBe(true);
    expect(button('Increase: Current').disabled).toBe(true);
    expect(button('Decrease: Current').disabled).toBe(true);
    await send('warning_installer_config_unreadable');
    expect(screen.queryByRole('slider')).toBeNull();
    expect(screen.getByText('Set the installation maximum before adjusting the limit.')).toBeTruthy();
  });

  it('clears the temporary limit through the runner', async () => {
    await start('temporary_limit');
    fake.http.on('POST', path('clear-temporary-limit'), accepted());
    expect(screen.queryByRole('button', { name: 'Remove the limit' })).toBeNull();
    await fireEvent.click(button('Temporary'));
    await fireEvent.click(button('Remove the limit'));
    await advance(0);
    expect(fake.http.sent('POST', path('clear-temporary-limit'))).toHaveLength(1);
    expect(button('Remove the limit').disabled).toBe(true);
    await send('charging', snapshot => { snapshot.settings_rev = 9; });
    expect(screen.queryByRole('button', { name: 'Remove the limit' })).toBeNull();
    expect(screen.queryByText('In progress…')).toBeNull();
  });
});

describe('m5-manual-start web-ui', () => {
  type Snapshot = ReturnType<typeof stateFixture>;
  const sentence = en['charge.gate.manual_start'];
  const waits = (change?: (snapshot: Snapshot) => void) => send('charging', snapshot => {
    snapshot.status = { kind: 'paused', paused_by: 'gate', fault_state: null };
    Object.assign(snapshot, { requested: { kind: 'pause' }, closed_gates: ['manual_start'], resume_in_ms: null, vehicle_connected: true });
    change?.(snapshot);
  });
  // Load shedding leaves no room: its cap binds and closes "below minimum".
  const noRoom = (snapshot: Snapshot) => {
    snapshot.closed_gates.unshift('below_minimum');
    Object.assign(snapshot.limits, { binding: 'load_shedding', permitted_ma: 0, caps: { ...snapshot.limits.caps, load_shedding: 0 } });
    snapshot.shedding = { ...stateFixture('sheddingActive').shedding!, state: 'active' };
  };
  const resumes = () => fake.http.sent('POST', path('resume'));

  it('scenario_plain_wait: the sentence, Start, no other item and no warning colour', async () => {
    await start('charging');
    await waits();
    expect(screen.getByText(sentence)).toBeTruthy();
    expect(document.querySelector('.banner-count')).toBeNull();
    expect(document.querySelector('.banner.warning, .status-card.warning')).toBeNull();
    fake.http.on('POST', path('resume'), accepted());
    await fireEvent.click(button('Start'));
    await advance(0);
    expect(resumes()).toHaveLength(1);
    expect(resumes()[0]!.body).toBe('{}');
  });

  it('scenario_waiting_during_load_shedding: Start stays, and no resume by itself is promised', async () => {
    await start('charging');
    await waits(noRoom);
    expect(screen.getByText(sentence)).toBeTruthy();
    expect(main()?.textContent?.trim()).toBe('Start');
    expect(document.querySelector('.banner')!.textContent).toContain('Cannot charge now: the house uses too much.');
    expect(document.body.textContent).not.toContain('Resumes by itself');
  });

  it('confirms a Start given during load shedding once the gate has opened', async () => {
    await start('charging');
    await waits(noRoom);
    fake.http.on('POST', path('resume'), accepted());
    await fireEvent.click(button('Start'));
    await advance(0);
    await waits(snapshot => {
      noRoom(snapshot);
      snapshot.closed_gates = ['below_minimum'];
      snapshot.settings_rev = 9;
    });
    await advance(5000);
    expect(screen.queryByText(en['command.not_confirmed'])).toBeNull();
    expect(document.body.textContent).toContain('Resumes by itself');
  });

  it('scenario_no_car_to_start, scenario_paused_without_a_car', async () => {
    await start('charging');
    await waits(snapshot => { snapshot.vehicle_connected = false; snapshot.status.kind = 'disconnected'; });
    expect(main()).toBeNull();
    expect(screen.getByText(sentence)).toBeTruthy();
    await waits(snapshot => { snapshot.vehicle_connected = false; snapshot.status.paused_by = 'user_pause'; });
    expect(main()).toBeNull();
    await waits(snapshot => {
      snapshot.vehicle_connected = false;
      snapshot.session_limit = { target_s: 60, used_s: 60, reached: true };
      snapshot.closed_gates = ['session_limit', 'manual_start'];
    });
    expect(main()).toBeNull();
  });

  it('scenario_presence_unknown, user pause, reached limit and a further gate', async () => {
    await start('charging');
    await waits(snapshot => { snapshot.vehicle_connected = null; });
    expect(main()?.textContent?.trim()).toBe('Start');
    await waits(snapshot => { snapshot.status.paused_by = 'user_pause'; });
    expect(main()?.textContent?.trim()).toBe('Resume');
    await waits(snapshot => {
      snapshot.session_limit = { target_s: 60, used_s: 60, reached: true };
      snapshot.closed_gates = ['session_limit', 'manual_start'];
    });
    expect(main()?.textContent?.trim()).toBe('Resume without limit');
    expect(screen.queryByText(sentence)).toBeNull();
    await waits(snapshot => { snapshot.closed_gates = ['firmware_update', 'manual_start']; });
    expect(main()).toBeNull();
  });

  it('says a refused Start without repeating the sentence as a reason', async () => {
    await start('charging');
    await waits();
    fake.http.on('POST', path('resume'), apiError(409, 'gate_closed', { gates: ['manual_start'] }));
    await fireEvent.click(button('Start'));
    await advance(0);
    expect(screen.getByText(en['charge.gate.unknown'])).toBeTruthy();
    expect(document.body.textContent).not.toContain('Charging blocked');
  });
});

describe('m2-session-limits web-ui', () => {
  const banner = () => document.querySelector('.banner')!;
  const card = () => document.querySelector('.status-card')!;
  async function thisCharge() {
    await fireEvent.click(button('This charge'));
  }
  async function set(body: object) {
    fake.http.on('POST', path('session-limit'), accepted());
    await fireEvent.click(button('Apply limit'));
    await advance(0);
    const requests = fake.http.sent('POST', path('session-limit'));
    expect(requests).toHaveLength(1);
    expect(JSON.parse(requests[0]!.body!)).toEqual(body);
  }

  it('scenario_two_hours, scenario_fine_step', async () => {
    await start('charging');
    await thisCharge();
    expect(screen.getByText('The limit counts from now.')).toBeTruthy();
    await fireEvent.click(button('Increase: Duration'));
    expect(stepper()).toBe('2 h 05');
    await fireEvent.click(button('Decrease: Duration'));
    await set({ duration_s: 7200 });
    expect(screen.getByText('In progress…')).toBeTruthy();
    await send('charging', snapshot => { snapshot.settings_rev = 9; });
    expect(screen.getByText('In progress…')).toBeTruthy();
    await send('session_limit_time', snapshot => {
      snapshot.settings_rev = 9;
      snapshot.session_limit = { target_s: 7200, used_s: 0, reached: false };
    });
    expect(screen.queryByText('In progress…')).toBeNull();
  });

  it('sends an energy in steps of 1 kWh', async () => {
    await start('charging');
    await thisCharge();
    await fireEvent.click(button('Energy'));
    await fireEvent.click(button('Increase: Energy'));
    await set({ energy_wh: 11000 });
  });

  it('keeps inside the bounds of the steps', async () => {
    await start('charging');
    await thisCharge();
    await slide('Duration', 1);
    await fireEvent.click(button('Decrease: Duration'));
    expect(stepper()).toBe('5 min');
    expect(button('Decrease: Duration').disabled).toBe(true);
    await fireEvent.click(button('Energy'));
    for (let press = 0; press < 9; press += 1) await fireEvent.click(button('Decrease: Energy'));
    expect(button('Decrease: Energy').disabled).toBe(true);
    await set({ energy_wh: 1000 });
  });

  const stepper = () => document.querySelector('.stepper strong')!.textContent;
  const range = () => screen.getByRole<HTMLInputElement>('slider', { name: 'Current' });
  const slider = (name: string) => screen.getByRole<HTMLInputElement>('slider', { name });
  const slide = (name: string, position: number) => fireEvent.input(slider(name), { target: { value: String(position) } });
  const limited = (target: { target_s: number } | { target_wh: number }) => send('charging', snapshot => {
    snapshot.session_limit = { ...target, ...'target_s' in target ? { used_s: 0 } : { used_wh: 0 }, reached: false };
  });

  it('scenario_long_duration_in_one_gesture', async () => {
    await start('charging');
    await thisCharge();
    const last = Number(slider('Duration').max);
    const shown: (string | null)[] = [];
    for (const position of [0, 1, last - 1, last]) {
      await slide('Duration', position);
      shown.push(stepper());
    }
    expect(shown).toEqual(['5 min', '10 min', '20 h', '24 h']);
    await set({ duration_s: 86400 });
  });

  it('scenario_value_set_elsewhere', async () => {
    await start('charging');
    await limited({ target_wh: 7000 });
    await thisCharge();
    expect(stepper()).toBe('7 kWh');
    expect(slider('Energy').value).toBe('1');
    expect(slider('Energy').getAttribute('aria-valuetext')).toBe('7 kWh');
    await slide('Energy', 2);
    await set({ energy_wh: 10000 });
  });

  // An arrow moves a slider by one position: none may be a dead end.
  it.each([{ target_wh: 3000 }, { target_s: 420 }])('a value between the first two positions leaves room below: %o', async target => {
    await start('charging');
    await limited(target);
    await thisCharge();
    const name = 'target_wh' in target ? 'Energy' : 'Duration';
    expect(slider(name).value).toBe('1');
    await slide(name, 0);
    expect(stepper()).toBe('target_wh' in target ? '1 kWh' : '5 min');
  });

  it('scenario_temporary_limit', async () => {
    await start('charging');
    await fireEvent.click(button('Temporary'));
    expect(screen.getAllByRole('slider').map(input => input.getAttribute('aria-label'))).toEqual(['Current', 'Duration']);
    expect([...document.querySelectorAll('.stepper strong')].map(value => value.textContent)).toEqual(['16 A', '1 h']);
    for (const name of ['Decrease: Current', 'Increase: Current', 'Decrease: Duration', 'Increase: Duration']) {
      expect(button(name).disabled).toBe(false);
    }
    fake.http.on('POST', path('temporary-limit'), accepted());
    await fireEvent.click(button('Increase: Duration'));
    await fireEvent.click(button('Apply limit'));
    await advance(0);
    expect(JSON.parse(fake.http.sent('POST', path('temporary-limit'))[0]!.body!)).toEqual({ limit_ma: 16000, duration_s: 3900 });
  });

  it('offers only the removal of the choice shown', async () => {
    const both = () => send('temporary_limit', snapshot => { snapshot.session_limit = { target_s: 7200, used_s: 0, reached: false }; });
    await start('temporary_limit');
    await both();
    const removals = () => screen.queryAllByRole('button', { name: 'Remove the limit' });
    expect(removals()).toHaveLength(0);
    for (const [choice, command] of [['Temporary', 'clear-temporary-limit'], ['This charge', 'clear-session-limit']] as const) {
      await fireEvent.click(button(choice));
      expect(removals()).toHaveLength(1);
      fake.http.on('POST', path(command), accepted());
      await fireEvent.click(removals()[0]!);
      await advance(0);
      expect(fake.http.sent('POST', path(command))).toHaveLength(1);
      // Confirmed, then another client sets both again.
      await send('charging', snapshot => { snapshot.settings_rev = 9; });
      await both();
    }
  });

  it('still removes a temporary limit while the clock is not set', async () => {
    await start('temporary_limit');
    await send('temporary_limit', snapshot => { snapshot.clock.state = 'unset'; });
    await fireEvent.click(button('Temporary'));
    expect(button('Remove the limit').disabled).toBe(false);
    expect(button('Apply limit').disabled).toBe(true);
  });

  it('a press keeps the kind shown when another client removes the limit', async () => {
    await start('charging');
    await limited({ target_wh: 10000 });
    await thisCharge();
    await fireEvent.click(button('Increase: Energy'));
    await send('charging');
    expect(stepper()).toBe('11 kWh');
    await set({ energy_wh: 11000 });
  });

  it('shows a limit set elsewhere once its own command is confirmed', async () => {
    await start('charging');
    await thisCharge();
    await fireEvent.click(button('Energy'));
    await fireEvent.click(button('Increase: Energy'));
    await set({ energy_wh: 11000 });
    await send('charging', snapshot => {
      snapshot.settings_rev = 9;
      snapshot.session_limit = { target_wh: 11000, used_wh: 0, reached: false };
    });
    await limited({ target_s: 3600 });
    expect(button('Duration').getAttribute('aria-pressed')).toBe('true');
    expect(stepper()).toBe('1 h');
    await limited({ target_wh: 5000 });
    expect(stepper()).toBe('5 kWh');
  });

  it('a confirmed command of one kind keeps the unapplied edit of the other', async () => {
    await start('charging');
    await fireEvent.input(range(), { target: { value: '11' } });
    await thisCharge();
    await set({ duration_s: 7200 });
    await send('charging', snapshot => {
      snapshot.settings_rev = 9;
      snapshot.session_limit = { target_s: 7200, used_s: 0, reached: false };
    });
    await fireEvent.click(button('Permanent'));
    expect(range().value).toBe('11');

    await thisCharge();
    await fireEvent.click(button('Increase: Duration'));
    await fireEvent.click(button('Permanent'));
    fake.http.on('POST', path('permanent-limit'), json(200, { settings_rev: 10 }));
    await fireEvent.click(button('Apply limit'));
    await advance(0);
    await send('charging', snapshot => {
      snapshot.settings_rev = 10;
      Object.assign(snapshot.limits, { permanent_ma: 11000, user_limit_ma: 11000 });
    });
    expect(screen.queryByText('In progress…')).toBeNull();
    await thisCharge();
    expect(stepper()).toBe('2 h 05');
  });

  it.each([
    [{ target_s: 300 }, 'Increase: Duration', '10 min', { duration_s: 600 }],
    [{ target_s: 5000 }, 'Increase: Duration', '1 h 25', { duration_s: 5100 }],
    [{ target_s: 5000 }, 'Decrease: Duration', '1 h 20', { duration_s: 4800 }],
    [{ target_s: 86300 }, 'Increase: Duration', '24 h', { duration_s: 86400 }],
    [{ target_wh: 1500 }, 'Increase: Energy', '2 kWh', { energy_wh: 2000 }],
    [{ target_wh: 1500 }, 'Decrease: Energy', '1 kWh', { energy_wh: 1000 }],
    [{ target_wh: 199500 }, 'Increase: Energy', '200 kWh', { energy_wh: 200000 }],
  ])('from %o, %s goes to the step: %s', async (target, press, shown, body) => {
    await start('charging');
    await limited(target);
    await thisCharge();
    await fireEvent.click(button(press));
    expect(stepper()).toBe(shown);
    await set(body);
  });

  it('stops at 24 h and at 200 kWh', async () => {
    await start('charging');
    await limited({ target_s: 86400 });
    await thisCharge();
    expect(button('Increase: Duration').disabled).toBe(true);
    await fireEvent.click(button('Energy'));
    await limited({ target_wh: 200000 });
    expect(button('Increase: Energy').disabled).toBe(true);
  });

  it('says a missing meter value rather than the plug-in while the car is away', async () => {
    await start('session_limit_waiting');
    await send('sheddingFallback', snapshot => {
      snapshot.vehicle_connected = false;
      snapshot.session_limit = { target_wh: 10000, used_wh: 0, reached: false };
    });
    expect(banner().textContent).not.toContain('plug-in');
  });

  it('names the reached limit on a stale page, where no banner says it', async () => {
    await start('session_limit_reached_time');
    await advance(5001);
    fake.ws.last.serverClose();
    await advance(0);
    expect(document.querySelector('.banner')).toBeNull();
    expect(card().textContent).toContain('Limit of this charge reached');
  });

  it('scenario_clock_not_set: this charge can still be set', async () => {
    await start('charging');
    await send('charging', snapshot => { snapshot.clock.state = 'unset'; });
    await thisCharge();
    expect(screen.queryByText('Set the charger clock first.')).toBeNull();
    await set({ duration_s: 7200 });
  });

  it('shows the limit in force and removes it', async () => {
    await start('session_limit_energy');
    expect(screen.queryByRole('button', { name: 'Remove the limit' })).toBeNull();
    await thisCharge();
    expect(button('Energy').getAttribute('aria-pressed')).toBe('true');
    expect(document.querySelector('.stepper strong')?.textContent).toBe('200 kWh');
    fake.http.on('POST', path('clear-session-limit'), accepted());
    await fireEvent.click(button('Remove the limit'));
    await advance(0);
    expect(fake.http.sent('POST', path('clear-session-limit'))).toHaveLength(1);
    await send('charging', snapshot => { snapshot.settings_rev = 9; });
    expect(screen.queryByRole('button', { name: 'Remove the limit' })).toBeNull();
    expect(screen.queryByText('In progress…')).toBeNull();
  });

  it('scenario_in_progress, scenario_time_of_a_session_limit', async () => {
    await start('charging');
    await send('charging', snapshot => { snapshot.session_limit = { target_wh: 10000, used_wh: 4200, reached: false }; });
    expect(fact('5.8 kWh left').querySelector('dd')?.textContent).toBe('4.2 of 10 kWh');
    expect(screen.queryByText('Session energy')).toBeNull();
    expect(fact('Charging time')).toBeTruthy();
    await send('charging', snapshot => { snapshot.session_limit = { target_s: 7200, used_s: 4210, reached: false }; });
    expect(fact('50 min left').querySelector('dd')?.textContent).toBe('1 h 10 of 2 h');
    expect(fact('Session energy')).toBeTruthy();
    expect(screen.queryByText('Charging time')).toBeNull();
  });

  it('scenario_reached', async () => {
    await start('session_limit_reached_time');
    expect(banner().textContent).toContain('Stopped after 2 h, as asked. Unplugging removes the limit.');
    expect(banner().classList.contains('info')).toBe(true);
    expect(banner().querySelector('.banner-count')).toBeNull();
    expect(card().querySelector('p')).toBeNull();
    expect(document.body.textContent).not.toMatch(/session_limit|Limit of this charge reached|currently blocked/);
  });

  it('scenario_set_before_plug_in', async () => {
    await start('session_limit_waiting');
    expect(banner().textContent).toContain('The limit counts from plug-in.');
    expect(fact('10 kWh left').querySelector('dd')?.textContent).toBe('0 of 10 kWh');
    await thisCharge();
    expect(screen.getAllByText('The limit counts from plug-in.')).toHaveLength(2);
  });

  it('scenario_session_limit_reached', async () => {
    await start('session_limit_reached_energy');
    fake.http.on('POST', path('resume'), accepted());
    await fireEvent.click(button('Resume without limit'));
    await advance(0);
    expect(fake.http.sent('POST', path('resume'))).toHaveLength(1);
  });

  it('scenario_session_limit_reached_at_night_in_mode_solar', async () => {
    await start('solarWaiting');
    await send('solarWaiting', snapshot => {
      snapshot.session_limit = { target_wh: 10000, used_wh: 10000, reached: true };
      snapshot.closed_gates = ['below_minimum', 'session_limit'];
    });
    expect(button('Resume without limit')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Stay paused' })).toBeNull();
    expect(banner().textContent).toContain('Stopped after 10 kWh');
    expect(banner().querySelector('.banner-count')).toBeNull();
  });

  it.each([
    ['user_pause', 'Resume'],
    ['min_off_time', 'Resume without limit'],
  ])('a reached limit with the charge paused by %s offers %s', async (pausedBy, name) => {
    await start('session_limit_reached_time');
    await send('session_limit_reached_time', snapshot => { snapshot.status.paused_by = pausedBy; });
    expect(main()?.textContent?.trim()).toBe(name);
  });

  it('says the reached limit in French, without the word of a gate', async () => {
    setLang('fr');
    await start('session_limit_reached_time');
    expect(banner().textContent).toContain('Arrêtée après 2 h, comme prévu. Débrancher enlève la limite.');
    expect(main()?.textContent?.trim()).toBe('Reprendre sans limite');
  });
});

describe('6.4 Charge details', () => {
  // jsdom provides the element but delegates native modal behavior to browsers.
  beforeEach(() => {
    Object.defineProperty(HTMLDialogElement.prototype, 'showModal', {
      configurable: true,
      value(this: HTMLDialogElement) { this.open = true; },
    });
  });
  afterEach(() => { Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal'); });

  async function details() {
    await fireEvent.click(button('Details'));
    return within(screen.getByRole('dialog', { name: 'Details' }));
  }
  function row(label: HTMLElement) { return label.closest('div')!; }

  it('lists every cap with its value, closed gates and controller readings', async () => {
    await start('cableLimited');
    await send('cableLimited', snapshot => {
      snapshot.limits.caps = { comms_loss: 6000, cable: 13000, controller_max: 40000, installer: 32000, user: 16000 };
      snapshot.closed_gates = ['below_minimum'];
    });
    const panel = await details();
    for (const [label, value] of [['Controller communication', 6], ['Cable', 13], ['Controller maximum', 40],
      ['Installation maximum', 32], ['User limit', 16]] as const) {
      expect(row(panel.getByText(label)).textContent).toContain(`${value} A`);
    }
    expect(panel.getByText('Below the minimum charging current')).toBeTruthy();
    expect(row(panel.getByText('Voltage')).textContent).toMatch(/\d+ V/);
    expect(row(panel.getByText('Allowed maximum')).textContent).toContain('13 A');
    expect(row(panel.getByText('Chosen limit')).textContent).toContain('16 A');
    expect(panel.getByText('Fault')).toBeTruthy();
  });

  it('scenario_cable_that_limits_nothing, and the link in order', async () => {
    await start('charging');
    await send('charging', snapshot => { snapshot.limits.caps.cable = null; snapshot.limits.cable_at_least_ma = 32000; });
    const panel = await details();
    expect(row(panel.getByText('Controller communication')).textContent).toContain('OK');
    expect(row(panel.getByText('Cable')).textContent).toContain('32 A or more');
    await send('charging', snapshot => { snapshot.limits.caps.cable = null; delete snapshot.limits.cable_at_least_ma; });
    expect(row(panel.getByText('Cable')).textContent).toContain('—');
  });

  it('scenario_details_during_a_link_loss', async () => {
    await start('link_down');
    const panel = await details();
    expect(panel.getByText('Charging controller not responding')).toBeTruthy();
    for (const label of ['Controller communication', 'Cable', 'Controller maximum', 'Installation maximum', 'User limit']) {
      expect(row(panel.getByText(label)).textContent?.trim()).toBe(label);
    }
    expect(row(panel.getByText('Allowed maximum')).textContent).toContain('—');
    expect(row(panel.getByText('Session energy')).textContent).toContain('5.3 kWh');
    expect(document.body.textContent).not.toMatch(/\d\s*A\b/);
  });

  it('hides current on an already open panel as the controller fails', async () => {
    await start('charging');
    const panel = await details();
    expect(row(panel.getByText('Measured current')).textContent).toMatch(/\d\s*A\b/);
    await send('link_down');
    expect(document.body.textContent).not.toMatch(/\d\s*A\b/);
  });
});

describe('7.8 Charge warnings', () => {
  let openedTitles: (string | null | undefined)[];

  beforeEach(() => {
    openedTitles = [];
    vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
    Object.defineProperties(HTMLDialogElement.prototype, {
      showModal: { configurable: true, value(this: HTMLDialogElement) {
        const label = this.getAttribute('aria-labelledby');
        openedTitles.push(label ? document.getElementById(label)?.textContent : null);
        this.open = true;
      } },
      close: { configurable: true, value(this: HTMLDialogElement) {
        this.open = false;
        this.dispatchEvent(new Event('close'));
      } },
    });
  });
  afterEach(() => {
    Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
    Reflect.deleteProperty(HTMLDialogElement.prototype, 'close');
    history.replaceState(null, '', '/');
  });

  async function openWarnings(label: string) {
    const details = screen.getByText(label, { exact: false }).closest('details')!;
    details.open = true;
    details.dispatchEvent(new Event('toggle'));
    await tick();
    return within(details);
  }

  it('opens the detail for each active warning', async () => {
    await start('fault');
    const warnings = [...new Set(Object.keys(fixtures.states)
      .filter(name => name.startsWith('warning_')).flatMap(name => stateFixture(name).warnings))];
    expect(warnings).toHaveLength(16);
    await send('fault', snapshot => { snapshot.warnings = warnings; });
    const list = await openWarnings('16 warnings');
    for (const code of warnings) {
      const title = t('warning.' + code);
      const badge = list.getByRole('button', { name: title });
      expect(badge.textContent).toContain('▲');
      await fireEvent.click(badge);
      expect(openedTitles.at(-1)).toBe(title);
      const detail = within(screen.getByRole('dialog', { name: title }));
      expect(detail.getByRole('heading', { name: title })).toBeTruthy();
      await fireEvent.click(detail.getByRole('button', { name: 'Close' }));
      expect(document.activeElement).toBe(badge);
    }
  });

  it('closes the list on a press outside it, but not in the window of an alert', async () => {
    await start('warning_ap_password_default');
    const title = 'Default access point password';
    const list = await openWarnings('1 warning');
    const details = screen.getByText('1 warning', { exact: false }).closest('details')!;
    const badge = list.getByRole('button', { name: title });
    await fireEvent.pointerDown(badge);
    expect(details.open).toBe(true);
    await fireEvent.click(badge);
    await fireEvent.pointerDown(screen.getByRole('dialog', { name: title }));
    expect(details.open).toBe(true);
    await fireEvent.pointerDown(document.body);
    expect(details.open).toBe(false);
  });

  it('scenario_default_access_point_password', async () => {
    const action = 'Change access-point password';
    const title = 'Default access point password';
    const ap = '/api/v1/installer/ap-password';
    fake.http.on('POST', '/api/v1/auth/login', json(200, {
      token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600,
    })).on('PUT', ap, json(200, {})).on('GET', '/api/v1/installer/host-names', json(200, { extra_host_names: [] }));
    await start('warning_ap_password_default');
    await fireEvent.click((await openWarnings('1 warning')).getByRole('button', { name: title }));
    let detail = within(screen.getByRole('dialog', { name: title }));
    const login = detail.getByRole('link', { name: action });
    expect(login.getAttribute('href')).toBe('#network');
    expect(detail.queryByLabelText('New access-point password')).toBeNull();

    history.replaceState(null, '', '#access');
    await fireEvent(window, new HashChangeEvent('hashchange'));
    const pin = screen.getByLabelText<HTMLInputElement>('Installer password', { exact: true });
    await fireEvent.input(pin, { target: { value: 'testlogin' } });
    await fireEvent.submit(pin.form!);
    await advance(0);

    history.replaceState(null, '', '#charge');
    await fireEvent(window, new HashChangeEvent('hashchange'));
    await fireEvent.click((await openWarnings('1 warning')).getByRole('button', { name: title }));
    detail = within(screen.getByRole('dialog', { name: title }));
    const password = detail.getByLabelText<HTMLInputElement>('New access-point password');
    await fireEvent.input(password, { target: { value: 'NewWifiPass42' } });
    await fireEvent.submit(password.form!);
    expect(password.value).toBe('');
    await advance(0);
    expect(fake.http.sent('PUT', ap)).toHaveLength(1);
    expect(detail.getByText('Saved. Changes apply at the next restart.')).toBeTruthy();
  });
});

describe('m2-grid-voltage web-ui', () => {
  beforeEach(() => {
    Object.defineProperty(HTMLDialogElement.prototype, 'showModal', {
      configurable: true,
      value(this: HTMLDialogElement) { this.open = true; },
    });
  });
  afterEach(() => { Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal'); });

  async function voltageRow() {
    await fireEvent.click(button('Details'));
    return within(screen.getByRole('dialog', { name: 'Details' })).getByText('Voltage').closest('div')!;
  }

  it('scenario_measured_voltage shows whole volts marked measured less than a minute ago', async () => {
    await start('charging');
    await send('charging', snapshot => {
      snapshot.measurements.voltage_mv = { value: 236400, age_ms: 42000, stale: false };
      snapshot.measurements.voltage_source = 'measured';
    });
    const voltage = (await voltageRow()).textContent;
    expect(voltage).toContain('236 V');
    expect(voltage).toContain('Measured less than a minute ago');
    expect(voltage).not.toContain('Configured value');
  });

  it('scenario_configured_voltage marks the voltage as the configured value', async () => {
    await start('charging');
    await send('charging', snapshot => {
      snapshot.measurements.voltage_mv = { value: 230000, age_ms: 0, stale: false };
      snapshot.measurements.voltage_source = 'nominal';
    });
    expect((await voltageRow()).textContent).toContain('230 V');
    expect((await voltageRow()).textContent).toContain('Configured value');
  });

  it('shows the warning voltage_check_disabled in both languages', async () => {
    await start('charging');
    await send('charging', snapshot => { snapshot.warnings = ['voltage_check_disabled']; });
    const list = screen.getByText('1 warning', { exact: false }).closest('details')!;
    list.open = true;
    list.dispatchEvent(new Event('toggle'));
    await tick();
    expect(within(list).getByRole('button', { name: 'Voltage check off' })).toBeTruthy();
    expect(en['warning_detail.voltage_check_disabled']).toContain('did not confirm the voltage');
    expect(fr['warning.voltage_check_disabled']).toBe('Contrôle de tension désactivé');
    expect(fr['warning_detail.voltage_check_disabled']).not.toMatch(/micrologiciel/i);
  });
});
