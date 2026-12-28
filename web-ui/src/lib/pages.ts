/** The settings pages by subject, in the order of the list. */
export const groups = {
  charge: ['schedule', 'solar', 'shedding', 'vehicle'],
  connections: ['network', 'mqtt', 'measurements'],
  charger: ['electrical', 'safety', 'energy', 'display', 'firmware', 'access'],
} as const;
export type SettingsPage = typeof groups[keyof typeof groups][number];
export const settingsPages: readonly SettingsPage[] = Object.values(groups).flat();
/** The pages that the installer can open: the others always ask for the password. */
export const openable: readonly SettingsPage[] = settingsPages.filter(page => page !== 'electrical' && page !== 'safety' && page !== 'access');
export const icons = {
  schedule: 'schedule', solar: 'solar', shedding: 'shedding', vehicle: 'vehicle', network: 'network', mqtt: 'mqtt',
  measurements: 'measurements', electrical: 'panel', safety: 'shield', energy: 'counter', display: 'light', firmware: 'device', access: 'key',
} as const;
