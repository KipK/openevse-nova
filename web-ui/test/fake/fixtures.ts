// The contract's examples and their derived variants (scripts/fixtures-lib.mjs), parsed from api/openapi.yaml at test time.
import { parse } from 'yaml';
import openapi from '../../../api/openapi.yaml?raw';
import { extractFixtures } from '../../scripts/fixtures-lib.mjs';

/* eslint-disable @typescript-eslint/no-explicit-any -- fixtures are untyped JSON until the API types land (group 5) */
export type Json = any;

export const fixtures: { states: Record<string, Json>; ws: Json[]; info: Json; samples: { schema: string; name: string; value: Json }[] } =
  extractFixtures(openapi);

/** A fresh copy of a State example or variant: `charging`, `link_down`, `paused_gate`, `warning_clock_jump`, … */
export function stateFixture(name: string): Json {
  const found = fixtures.states[name];
  if (!found) throw new Error(`no state fixture '${name}'; have ${Object.keys(fixtures.states).join(', ')}`);
  return structuredClone(found);
}

export function infoFixture(): Json {
  return structuredClone(fixtures.info);
}

export function setupInfoFixture() {
  const info = infoFixture();
  return { ...info, network: { station: null, access_point: { ssid: info.hostname, clients: 1 }, join: null } };
}

export function setupSystemFixture(ssid = '') {
  return {
    nominal_voltage_mv: 230000, hostname: infoFixture().hostname, extra_host_names: [],
    sntp_server: 'pool.ntp.org', wifi_ssid: ssid, wifi_psk_set: !!ssid,
  };
}

/** `info` as published after a join step: `patch` replaces members of `network` (`station`, `access_point`, `join`). */
export function networkInfo(patch: Record<string, Json>, base: Json = infoFixture()): Json {
  return { ...base, network: { ...base.network, ...patch } };
}

/** Serve the page "from" another host: `location.hostname` answers `host`, the rest is jsdom's. Undo with `vi.unstubAllGlobals()`. */
export function stubHostname(host: string, vi: { stubGlobal(name: string, value: unknown): unknown }) {
  const real = window.location;
  vi.stubGlobal('location', new Proxy(real, {
    get(target, prop) {
      if (prop === 'hostname') return host;
      const value = Reflect.get(target, prop, target);
      return typeof value === 'function' ? value.bind(target) : value;
    },
    set(target, prop, value) { return Reflect.set(target, prop, value, target); },
  }));
}

let contract: Json;

/**
 * The fields of a JSON body that the contract does not know: Nova refuses the whole document for one of them. Top level
 * only; nothing for a path that the contract does not hold or that has no named fields.
 */
export function unknownFields(method: string, path: string, body: string): string[] {
  contract ??= parse(openapi);
  const names: string[] = [];
  const collect = (schema: Json) => {
    if (schema?.$ref) return collect(contract.components.schemas[schema.$ref.split('/').pop()!]);
    names.push(...Object.keys(schema?.properties ?? {}));
    for (const part of [...schema?.allOf ?? [], ...schema?.oneOf ?? [], ...schema?.anyOf ?? []]) collect(part);
  };
  let request = contract.paths[path.split('?')[0]!]?.[method.toLowerCase()]?.requestBody;
  if (request?.$ref) request = contract.components.requestBodies[request.$ref.split('/').pop()!];
  collect(request?.content?.['application/json']?.schema);
  return names.length ? Object.keys(JSON.parse(body)).filter(key => !names.includes(key)) : [];
}

/** The first example of what `GET path` answers. */
export function answerFixture(path: string): Json {
  const answer = parse(openapi).paths[path].get.responses['200'].content['application/json'];
  return structuredClone((Object.values(answer.examples)[0] as { value: Json }).value);
}
