// The first portal page and the end page (m1-setup-network D7): which browser escape to offer, the address copy,
// and the one place the page leaves for another address (tests replace `go`).

/** Nova's own access-point address. The Android escape may fall back to it if `.local` fails there (7.1). */
export const AP_ADDRESS = '192.168.4.1';

export type Escape = { kind: 'intent' | 'apple'; href: string };

/** The "Open in browser" link for this user agent, or null (Windows and others open their browser by themselves). */
export function browserEscape(agent: string, hostname: string | undefined): Escape | null {
  if (/Android/.test(agent)) {
    // Until the hostname is known, the verified IP target (owner Q6 fallback).
    return { kind: 'intent', href: `intent://${hostname ? hostname.toLowerCase() + '.local' : AP_ADDRESS}/#Intent;scheme=http;end` };
  }
  return /iPhone|iPad|Macintosh/.test(agent) ? { kind: 'apple', href: '/success.html' } : null;
}

export function isPortal() {
  return new URLSearchParams(location.search).has('portal');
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
