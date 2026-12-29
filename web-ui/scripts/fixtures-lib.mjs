// Fixtures of the fake API (task 4.6): the OpenAPI examples, plus variants derived from them.
// Pure: takes the text of api/openapi.yaml. Used by scripts/fixtures.mjs (writes samples for api/check.sh)
// and by the tests (test/fake/fixtures.ts), so a fixture cannot drift from the contract.
import { parse } from 'yaml';

const clone = (x) => structuredClone(x);

/** Every measurement older than its maximum age, as when core 1 stopped refreshing or the link is down. */
function staleAll(s) {
  for (const [k, m] of Object.entries(s.measurements)) {
    if (m && typeof m === 'object') s.measurements[k] = { ...m, age_ms: Math.max(m.age_ms, 20000), stale: true };
  }
}

function unknownStatus(s) {
  s.status = { kind: 'unknown', paused_by: null, fault_state: null };
  s.vehicle_connected = null;
  s.resume_in_ms = null;
}

function pause(s, closedGates = []) {
  s.closed_gates = closedGates;
  s.requested = { kind: 'pause', current_ma: null };
  s.resume_in_ms = null;
  if (s.measurements.current_ma) s.measurements.current_ma = { ...s.measurements.current_ma, value: 0 };
}

const PAUSED_BY = {
  external: (s) => {
    s.requested = { kind: 'run', current_ma: s.limits.permitted_ma };
    s.measurements.current_ma.value = 0;
  },
  mode_off: (s) => {
    s.mode = 'off';
    pause(s, ['mode_off']);
  },
  user_pause: (s) => pause(s),
  gate: (s) => pause(s, ['below_minimum']),
  min_off_time: (s) => {
    s.requested = { kind: 'run', current_ma: s.limits.permitted_ma };
    s.measurements.current_ma.value = 0;
    s.resume_in_ms = 42000;
  },
  resuming: (s) => {
    s.requested = { kind: 'run', current_ma: s.limits.permitted_ma };
    s.measurements.current_ma.value = 0;
  },
};

/** Side effects of a warning on the rest of the state; the others only add the warning. */
const WARNING_EXTRAS = {
  temperature_limited: (s) => {
    s.limits.temperature_ma = 12000;
  },
  installer_config_unreadable: (s) => {
    s.limits.installer_max_ma = 0;
    s.limits.caps.installer = null;
    s.status = { kind: 'paused', paused_by: 'gate', fault_state: null };
    pause(s, ['installer_config_invalid']);
  },
  user_settings_lost: (s) => {
    s.mode = 'off';
    Object.assign(s.limits, { permanent_ma: 6000, user_limit_ma: 6000, permitted_ma: 6000, binding: 'user' });
    s.limits.caps.user = 6000;
    s.status = { kind: 'paused', paused_by: 'mode_off', fault_state: null };
    pause(s, ['mode_off']);
  },
};

/** Variants of the State document, derived from the charging example. Every enum member the UI must render has one. */
function stateVariants(schemas, base) {
  const out = {};
  const add = (name, mutate) => {
    const s = clone(base);
    mutate(s);
    out[name] = s;
  };

  add('link_syncing', (s) => {
    s.link = 'syncing';
    unknownStatus(s);
    for (const k of Object.keys(s.measurements)) if (k !== 'voltage_source' && k !== 'voltage_mv') s.measurements[k] = null;
    pause(s, ['controller_fault']);
    s.button_owned = false;
  });
  add('link_down', (s) => {
    s.link = 'down';
    unknownStatus(s);
    staleAll(s);
    s.limits.caps.comms_loss = 6000;
    Object.assign(s.limits, { permitted_ma: 6000, binding: 'comms_loss' });
    pause(s, ['heartbeat_unavailable']);
  });
  add('link_unsupported', (s) => {
    s.link = 'unsupported';
    unknownStatus(s);
    for (const k of Object.keys(s.measurements)) if (k !== 'voltage_source' && k !== 'voltage_mv') s.measurements[k] = null;
    pause(s, ['unsupported_controller']);
  });
  // core 1 stopped publishing: `link` is as of its last snapshot, `status` overrides it
  add('stalled', (s) => {
    unknownStatus(s);
    staleAll(s);
  });
  add('stale_measurements', (s) => {
    staleAll(s);
    s.vehicle_connected = null;
  });
  add('status_disconnected', (s) => {
    s.status = { kind: 'disconnected', paused_by: null, fault_state: null };
    s.vehicle_connected = false;
    pause(s);
    s.requested = { kind: 'run', current_ma: s.limits.permitted_ma };
  });
  add('status_connected', (s) => {
    s.status = { kind: 'connected', paused_by: null, fault_state: null };
    s.measurements.current_ma.value = 0;
  });
  add('status_disabled', (s) => {
    s.status = { kind: 'disabled', paused_by: null, fault_state: null };
    s.measurements.current_ma.value = 0;
  });
  add('fault', (s) => {
    s.status = { kind: 'fault', paused_by: null, fault_state: 5 };
    pause(s, ['controller_fault']);
  });
  // A hot controller applies less than the permitted current.
  add('temperature_hot', (s) => {
    s.limits.temperature_ma = 12000;
    s.warnings = ['temperature_limited'];
  });
  add('temporary_limit', (s) => {
    s.limits.temporary = { limit_ma: 10000, until_unix_s: 1790000000 };
    Object.assign(s.limits, { user_limit_ma: 10000, permitted_ma: 10000 });
    s.limits.caps.user = 10000;
    s.requested.current_ma = 10000;
  });
  // Session limits, with the longest figures the screen must hold.
  add('session_limit_energy', (s) => {
    s.session_limit = { target_wh: 200000, used_wh: 199900, reached: false };
  });
  add('session_limit_time', (s) => {
    s.session_limit = { target_s: 86400, used_s: 84000, reached: false };
  });
  add('session_limit_waiting', (s) => {
    Object.assign(s, clone(out.status_disconnected));
    s.session_limit = { target_wh: 10000, used_wh: 0, reached: false };
  });
  function reached(s, limit) {
    s.status = { kind: 'paused', paused_by: 'gate', fault_state: null };
    pause(s, ['session_limit']);
    s.session_limit = limit;
  }
  add('session_limit_reached_energy', s => reached(s, { target_wh: 200000, used_wh: 200000, reached: true }));
  add('session_limit_reached_time', s => reached(s, { target_s: 7200, used_s: 7200, reached: true }));
  // Vehicle limits, with the longest figures the screen must hold.
  const car = { soc_pct: 62, range_mi: 2000, charge_time_left_s: 604800, charge_limit_pct: 90, soc_age_s: 30, range_age_s: 30 };
  add('vehicle_limit_soc', (s) => {
    s.vehicle = car;
    s.session_limit = { target_soc_pct: 100, reached: false };
  });
  add('vehicle_limit_waiting', (s) => {
    s.vehicle = { ...car, soc_pct: 100, soc_age_s: null };
    s.session_limit = { target_soc_pct: 80, reached: false };
  });
  add('vehicle_limit_no_value', (s) => {
    s.vehicle = { ...car, range_mi: null, range_age_s: null };
    s.session_limit = { target_range_mi: 1000, reached: false };
  });
  add('vehicle_limit_reached', (s) => {
    s.vehicle = { ...car, soc_pct: 100 };
    reached(s, { target_soc_pct: 100, reached: true });
  });
  add('firmware_update', (s) => {
    s.firmware_update = { received_bytes: 524288, total_bytes: 1310720 };
  });

  for (const reason of schemas.Status.properties.paused_by.enum.filter((v) => v !== null)) {
    const apply = PAUSED_BY[reason];
    if (!apply) throw new Error(`fixtures: no variant for paused_by '${reason}'; add it to PAUSED_BY`);
    add(`paused_${reason}`, (s) => {
      s.status = { kind: 'paused', paused_by: reason, fault_state: null };
      apply(s);
    });
  }
  add('vehicle_waking', (s) => {
    Object.assign(s, clone(out.paused_resuming));
    s.vehicle_connected = null;
    s.vehicle_wake = 'waking';
  });
  add('vehicle_no_answer', (s) => {
    Object.assign(s, clone(out.status_connected));
    s.vehicle_wake = 'no_answer';
  });
  add('vehicle_short', (s) => {
    s.vehicle_wake = 'short';
    s.requested = { kind: 'run', current_ma: 8000 };
    s.limits.permitted_ma = 8000;
  });
  add('paused_gate_dwell', (s) => {
    PAUSED_BY.min_off_time(s);
    s.status = { kind: 'paused', paused_by: 'gate', fault_state: null };
    s.resume_in_ms = 30000;
  });

  for (const warning of schemas.StateWarning.enum) {
    add(`warning_${warning}`, (s) => {
      WARNING_EXTRAS[warning]?.(s);
      s.warnings = [warning];
    });
  }

  function uncommissioned(s, pin_status) {
    s.installer = { ...s.installer, pin_status, commissioned: false };
    s.limits.installer_max_ma = 0;
    s.limits.caps.installer = null;
    s.status = { kind: 'paused', paused_by: 'gate', fault_state: null };
    pause(s, ['installer_config_invalid']);
  }
  add('unclaimed', s => uncommissioned(s, 'unclaimed'));
  add('claimed_uncommissioned', s => uncommissioned(s, 'claimed'));
  add('claimed_uncommissioned_link_down', (s) => {
    Object.assign(s, clone(out.link_down));
    uncommissioned(s, 'claimed');
    unknownStatus(s);
    // Last observed while the controller was reachable.
    s.vehicle_connected = true;
  });
  add('recovery_required', (s) => {
    s.installer = { ...s.installer, pin_status: 'recovery_required' };
  });
  return out;
}

const SCHEMA_OF_EXAMPLE = (schemas, name) =>
  [name, `Error${name}`, name.replace(/^State.+/, 'State')].find((candidate) => candidate in schemas);

/**
 * @param {string} yamlText the text of api/openapi.yaml
 * @returns {{ samples: {schema: string, name: string, value: unknown}[], states: Record<string, any>, ws: any[], info: any }}
 *   `states`: the State examples and variants by name. `ws`: the WsMessage examples. `samples`: everything, ready for check.sh.
 */
export function extractFixtures(yamlText) {
  const doc = parse(yamlText);
  const schemas = doc.components.schemas;
  const samples = [];
  const states = {};

  for (const [name, example] of Object.entries(doc.components.examples)) {
    const schema = SCHEMA_OF_EXAMPLE(schemas, name);
    if (!schema) throw new Error(`fixtures: example ${name} matches no schema`);
    samples.push({ schema, name: `example_${name}`, value: clone(example.value) });
    if (schema === 'State') states[name.replace(/^State/, '').replace(/^./, (c) => c.toLowerCase())] = clone(example.value);
  }
  for (const [name, value] of Object.entries(stateVariants(schemas, doc.components.examples.StateCharging.value))) {
    states[name] = value;
    samples.push({ schema: 'State', name, value });
  }

  const ws = clone(schemas.WsMessage.examples);
  ws.forEach((message, i) => samples.push({ schema: 'WsMessage', name: `example_${i + 1}_${message.type}`, value: clone(message) }));
  const info = clone(schemas.WsInfo.examples[0].info);
  samples.push({ schema: 'Info', name: 'example', value: clone(info) });
  return { samples, states, ws, info };
}
