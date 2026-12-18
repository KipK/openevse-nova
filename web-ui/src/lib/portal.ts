// The first portal page and the end page (m1-setup-network D7): which browser escape to offer, the address copy,
// and the one place the page leaves for another address (tests replace `go`).

/** Nova's own access-point address. The Android escape may fall back to it if `.local` fails there (7.1). */
export const AP_ADDRESS = '192.168.4.1';

export type Escape = { kind: 'intent' | 'apple'; href: string };

/** The "Open in browser" link for this user agent, or null (Windows and others open their browser by themselves). */
export function browserEscape(agent: string, hostname: string | undefined): Escape | null {
  if (/Android/.test(agent)) {
    // Until the hostname is known, the verified IP target (owner Q6 fallback).
    return { kind: 'intent', href: `intent://${hostname ? hostname.toLowerCase() + '.local' : AP_ADDRESS}/?${ESCAPE_MARKER}#Intent;scheme=http;end` };
  }
  return /iPhone|iPad|Macintosh/.test(agent) ? { kind: 'apple', href: '/success.html' } : null;
}

/**
 * Query marker of the Android escape link. A page opened with it is the real browser, never the captive window,
 * even if `?portal` is also present (the probe redirect can reach the browser too; L3-2).
 */
export const ESCAPE_MARKER = 'from=portal';

/**
 * The page is the captive-portal window: `?portal`, no escape marker, and on Android only inside an Android System
 * WebView (`; wv)`, what the captive-portal app uses). Android opens Chrome on the portal's own probe URL, which Nova
 * redirects to `/?portal` too, so Chrome there is the browser (L3 8.2). Read once, at load.
 */
export function isPortal(agent = navigator.userAgent) {
  const query = new URLSearchParams(location.search);
  if (!query.has('portal') || query.has('from')) return false;
  return !/Android/.test(agent) || /; wv\)/.test(agent);
}

/** Drop `portal` and `from` from the address (no reload), so a reload or a hand-over to the browser starts clean. */
export function clearPortalQuery() {
  const query = new URLSearchParams(location.search);
  if (!query.has('portal') && !query.has('from')) return;
  query.delete('portal');
  query.delete('from');
  const search = query.size ? '?' + query : '';
  history.replaceState(history.state, '', location.pathname + search + location.hash);
}

export const navigation = {
  go(url: string) { location.href = url; },
};

/** `navigator.clipboard` needs a secure context; the access point is plain HTTP, so fall back to `execCommand`. */
export async function copyText(text: string): Promise<boolean> {
  try {
    if (isSecureContext && navigator.clipboard) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall through to the selection-based copy.
  }
  const field = document.createElement('input');
  field.value = text;
  field.readOnly = true;
  field.setAttribute('aria-hidden', 'true');
  field.style.cssText = 'position:fixed;top:0;opacity:0';
  document.body.append(field);
  field.select();
  field.setSelectionRange(0, text.length);
  try {
    return document.execCommand('copy');
  } catch {
    return false;
  } finally {
    field.remove();
  }
}

/** The page is served over the access point: its address, or an access point with no station up (as `info` says). */
export function onAccessPoint(info: { network?: { station: unknown; access_point: unknown } } | null | undefined) {
  return location.hostname === AP_ADDRESS || (!!info?.network?.access_point && !info.network.station);
}
