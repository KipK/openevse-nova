// Where the page can be put on a home screen (change m2-installable-app, D3).
type Offer = Event & { prompt(): Promise<unknown> };

let offer = $state.raw<Offer>();

/** Called before the app mounts: Chrome may offer the installation before Settings is ever opened. */
export function listenForInstall(): void {
  // On a computer the event is left alone, so the browser keeps its own install command.
  if (location.protocol !== 'https:' || !/Android/.test(navigator.userAgent)) return;
  addEventListener('beforeinstallprompt', event => {
    event.preventDefault();
    offer = event as Offer;
  });
}

/** `prompt`: Chrome holds its window ready. `apple`: only a sentence can help. */
export function installWay(): 'prompt' | 'apple' | undefined {
  // jsdom has no matchMedia.
  if (location.protocol !== 'https:' || window.matchMedia?.('(display-mode: standalone)').matches) return;
  if (offer) return 'prompt';
  const agent = navigator.userAgent;
  // An iPad may call itself a Mac: its touch screen tells them apart.
  if (/iPhone|iPad|iPod/.test(agent) || /Macintosh/.test(agent) && navigator.maxTouchPoints > 1) return 'apple';
}

/** An offer can be used once. */
export function promptInstall(): void {
  const held = offer;
  offer = undefined;
  void held?.prompt();
}
