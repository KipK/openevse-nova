import { describe, expect, it } from 'vitest';
import { allowsRequest, deriveHealth, measurementView, SILENCE_MS, type Connection, type HealthState } from '../src/lib/health';
import { stateFixture } from './fake/fixtures';

const NOW = 1_000_000;
const live: Connection = { open: true, lastMessageAtMs: NOW - 1000 };
const health = (name: string, conn: Connection = live) => deriveHealth(conn, stateFixture(name), NOW);
const MEASUREMENTS = ['current_ma', 'voltage_mv', 'session_energy_wh', 'temperature_ddegc', 'charge_time_s', 'lifetime_energy_wh'];

describe('D3 rows', () => {
  it('browser <-> Nova: stream closed, silent over 12 s, or no state yet -> fault, greyed, every control disabled', () => {
    const cases: [Connection, HealthState | null][] = [
      [{ open: false, lastMessageAtMs: NOW - 1000 }, stateFixture('charging')],
      [{ open: true, lastMessageAtMs: NOW - SILENCE_MS - 1 }, stateFixture('charging')],
      [{ open: true, lastMessageAtMs: null }, null],
    ];
    for (const [conn, state] of cases) {
      const h = deriveHealth(conn, state, NOW);
      expect(h.layer).toBe('browser');
      expect(h.banner).toEqual({ level: 'fault', key: 'health.no_connection' });
      expect([h.chargeCommands, h.installerActions]).toEqual([false, false]);
      expect(h.greyedAsOfMs).toBe(conn.lastMessageAtMs);
      for (const kind of ['read', 'command', 'installer'] as const) expect(allowsRequest(h, kind)).toBe(false);
    }
    expect(deriveHealth({ open: true, lastMessageAtMs: NOW - SILENCE_MS }, stateFixture('charging'), NOW).layer).toBe('charger');
  });

  it('Nova internal (status unknown, link up): fault, measurements hidden, no current figure, installer kept', () => {
    const h = health('stalled');
    expect(h.layer).toBe('nova');
    expect(h.banner).toEqual({ level: 'fault', key: 'health.nova_stalled' });
    expect([h.currentHidden, h.allowedMaxMa, h.allowedMaxTone]).toEqual([true, null, 'amber']);
    expect([h.chargeCommands, h.installerActions]).toEqual([false, true]);
  });

  it('Nova <-> controller: link down or unsupported read differently, no current figure, values greyed', () => {
    expect(health('link_down').banner).toEqual({ level: 'fault', key: 'health.controller_down' });
    expect(health('link_unsupported').banner).toEqual({ level: 'fault', key: 'health.controller_unsupported' });
    for (const name of ['link_down', 'link_unsupported']) {
      const h = health(name);
      expect([h.layer, h.currentHidden, h.allowedMaxMa, h.allowedMaxTone]).toEqual(['controller', true, null, 'amber']);
      expect([h.chargeCommands, h.installerActions]).toEqual([false, true]);
    }
  });

  it('starting (link syncing): info banner, values hidden, charge commands disabled', () => {
    const h = health('link_syncing');
    expect([h.layer, h.banner, h.currentHidden]).toEqual(['syncing', { level: 'info', key: 'health.syncing' }, true]);
    expect(measurementView(h, { value: 1, age_ms: 0, stale: false })).toEqual({ show: 'none' });
    expect([h.chargeCommands, h.installerActions]).toEqual([false, true]);
  });

  it('charger: no D3 banner, allowed maximum = permitted_ma, accent when nominal, neutral in mode Off and a fault', () => {
    const h = health('charging');
    expect([h.layer, h.banner, h.currentHidden, h.chargeCommands]).toEqual(['charger', null, false, true]);
    expect(h.allowedMaxMa).toBe(stateFixture('charging').limits.permitted_ma);
    expect(h.allowedMaxTone).toBe('accent');
    expect(health('modeOff').allowedMaxTone).toBe('neutral');
    expect(health('fault').allowedMaxTone).toBe('neutral');
  });
});

describe('scenarios', () => {
  it('scenario_rapi_link_cut_during_a_charge', () => {
    const state = stateFixture('link_down');
    expect(state.limits.binding).toBe('comms_loss');
    const h = deriveHealth(live, state, NOW);
    expect([h.layer, h.allowedMaxMa, h.chargeCommands]).toEqual(['controller', null, false]);
    const current = state.measurements.current_ma;
    expect(measurementView(h, current)).toEqual({ show: 'greyed', value: current.value, ageMs: current.age_ms });
    expect(measurementView(h, null)).toEqual({ show: 'none' });
  });

  it('scenario_core_stalled: the Nova fault, not the controller one, and no ampere value from the limits (F45)', () => {
    const state = stateFixture('stalled');
    state.limits.permitted_ma = 32000;
    for (const m of MEASUREMENTS) if (state.measurements[m]) state.measurements[m].stale = true;
    const h = deriveHealth(live, state, NOW);
    expect([h.layer, h.banner?.key, h.allowedMaxMa]).toEqual(['nova', 'health.nova_stalled', null]);
    for (const m of MEASUREMENTS) expect(measurementView(h, state.measurements[m]).show).toBe('none');
  });

  it('scenario_stale_current: greyed with its age, never live', () => {
    const state = stateFixture('charging');
    state.measurements.current_ma = { value: 15800, age_ms: 9000, stale: true };
    const h = deriveHealth(live, state, NOW);
    expect(measurementView(h, state.measurements.current_ma)).toEqual({ show: 'greyed', value: 15800, ageMs: 9000 });
    expect(measurementView(h, { value: 230000, age_ms: 500, stale: false })).toEqual({ show: 'live', value: 230000 });
  });

  it('scenario_unplugged_with_a_16_a_user_limit (I5): the allowed maximum shows 16 A', () => {
    const state = stateFixture('status_disconnected');
    Object.assign(state.limits, { user_limit_ma: 16000, installer_max_ma: 32000, permitted_ma: 16000 });
    state.vehicle_connected = false;
    expect(deriveHealth(live, state, NOW).allowedMaxMa).toBe(16000);
  });

  it('scenario_installer_actions_during_a_link_loss', () => {
    const h = health('link_down');
    expect(h.installerActions).toBe(true);
    expect(allowsRequest(h, 'installer')).toBe(true);
    expect(h.chargeCommands).toBe(false);
    expect(allowsRequest(h, 'command')).toBe(false);
  });
});

describe('property (I2, owner S1): every link x status x stream combination', () => {
  it('link != up, a stall or syncing never yields a limits figure or a charge command; installer kept when connected', () => {
    const links = ['syncing', 'up', 'down', 'unsupported'] as const;
    const kinds = ['unknown', 'disconnected', 'connected', 'charging', 'paused', 'disabled', 'fault'] as const;
    const conns: Connection[] = [live, { open: false, lastMessageAtMs: NOW }, { open: true, lastMessageAtMs: NOW - 20_000 }];
    let checked = 0;
    for (const link of links) for (const kind of kinds) for (const mode of ['normal', 'off'] as const) for (const conn of conns) {
      const state = stateFixture('charging');
      Object.assign(state, { link, mode });
      state.status.kind = kind;
      const h = deriveHealth(conn, state, NOW);
      const connected = conn === live;
      if (link !== 'up' || kind === 'unknown') {
        expect(h.allowedMaxMa, `${link}/${kind}`).toBeNull();
        expect(h.currentHidden).toBe(true);
        expect(h.chargeCommands).toBe(false);
        expect(allowsRequest(h, 'command')).toBe(false);
        if (connected) expect(h.installerActions).toBe(true);
      }
      if (!connected) expect([h.chargeCommands, h.installerActions]).toEqual([false, false]);
      checked++;
    }
    expect(checked).toBe(4 * 7 * 2 * 3);
  });
});
