/** What the forms of the two options share (load shedding, solar charging): a switch that hides their settings. */
import { tick } from 'svelte';
import type { ApiError } from './api';
import { t, formatNumber } from './i18n.svelte';

type Resource<F> = {
  readonly saving: boolean;
  readonly reading: boolean;
  readonly saveError: ApiError | undefined;
  value<K extends keyof F>(field: K): F[K] | undefined;
  edit<K extends keyof F>(field: K, value: F[K]): void;
  useStored(field: keyof F): void;
  save(): Promise<void> | undefined;
};

/**
 * `fields` is every field of the form, `numbers` its number inputs with whether each may be left empty. `apiNames`
 * maps a field of an API refusal to the form's one, with the factor between their units.
 */
export function createOptionForm<F extends { enabled: boolean }>(
  settings: Resource<F>,
  disabled: () => boolean,
  fields: readonly (keyof F & string)[],
  numbers: Partial<Record<keyof F & string, 'optional' | 'required'>>,
  apiNames: Record<string, [keyof F & string, number]> = {},
) {
  // A value the API cannot even take (negative, or a required one left empty), refused here.
  let refused = $state<keyof F & string>();
  const invalid = $derived.by((): string | undefined => {
    if (refused) return refused;
    const error = settings.saveError;
    if (error?.code !== 'invalid_field') return undefined;
    const field = String(error.details.field);
    return apiNames[field]?.[0] ?? field;
  });

  function edit<K extends keyof F>(field: K, value: F[K]) {
    refused = undefined;
    settings.edit(field, value);
  }

  function useStored(field: keyof F) {
    refused = undefined;
    settings.useStored(field);
  }

  return {
    get invalid() { return invalid; },
    get refused() { return refused; },
    /** A refusal that one of the fields carries. */
    get placed() { return (fields as readonly string[]).includes(invalid ?? ''); },
    edit,
    useStored,
    /** While the option is off its settings are hidden: an unsaved edit of one must not stay behind. */
    turn(on: boolean) {
      if (!on) for (const field of fields) if (field !== 'enabled') settings.useStored(field);
      edit('enabled', on as F['enabled']);
    },
    reason() {
      if (refused) return t('shedding.need_number');
      const { field, min, max } = settings.saveError!.details;
      if (typeof min !== 'number' || typeof max !== 'number') return t('shedding.invalid');
      const scale = apiNames[String(field)]?.[1] ?? 1;
      return t('shedding.range', { min: formatNumber(min / scale), max: formatNumber(max / scale) });
    },
    async submit(event: SubmitEvent & { currentTarget: HTMLFormElement }) {
      event.preventDefault();
      if (disabled() || settings.reading) return;
      const form = event.currentTarget;
      refused = (Object.keys(numbers) as (keyof F & string)[]).find(field => {
        const value = settings.value(field) as number | null | undefined;
        return value == null ? numbers[field] === 'required' : value < 0;
      });
      if (!refused) await settings.save();
      await tick();
      form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
    },
  };
}
