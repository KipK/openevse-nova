import { describe, expect, it, vi } from 'vitest';
import { createBuildCheck } from '../src/lib/build-check';

describe('build check (task 5.3)', () => {
  it('scenario_firmware_changed_while_the_page_was_open: another build in a later info reloads once', () => {
    const reload = vi.fn();
    const check = createBuildCheck(reload);
    expect(check.onInfo({ build: '522f708' })).toBe(false);
    expect(check.reference).toBe('522f708');
    // The stream drops (OTA restart) and the next connection's first info carries the new build.
    expect(check.onInfo({ build: '93b3ac9' })).toBe(true);
    expect(reload).toHaveBeenCalledTimes(1);
    // Info messages that arrive before the page is gone ask for nothing more.
    expect(check.onInfo({ build: '93b3ac9' })).toBe(false);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('an identical build does not reload, across many info messages and reconnects', () => {
    const reload = vi.fn();
    const check = createBuildCheck(reload);
    for (let i = 0; i < 5; i++) expect(check.onInfo({ build: '522f708' })).toBe(false);
    expect(reload).not.toHaveBeenCalled();
  });

  it('sends no GET /info: the build comes from the stream only', () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(() => Promise.reject(new Error('no fetch')));
    const check = createBuildCheck(vi.fn());
    check.onInfo({ build: '522f708' });
    check.onInfo({ build: '93b3ac9' });
    expect(fetchSpy).not.toHaveBeenCalled();
    fetchSpy.mockRestore();
  });
});
