// Build check (design D3, task 5.3). The first `info` message the stream delivers after the page loaded sets the
// page's reference `build`; a later `info` with another `build` reloads the page, so the UI matches the firmware after
// an OTA or a rollback. It reads the build from the stream only: it never sends `GET /api/v1/info`.

export interface BuildCheck {
  /** Feed every `info` message of the stream. Returns true when it asked for a reload. */
  onInfo(info: { build: string }): boolean;
  /** The reference build, null until the first `info`. */
  readonly reference: string | null;
}

export function createBuildCheck(reload: () => void = () => location.reload()): BuildCheck {
  let reference: string | null = null;
  let reloading = false;
  return {
    onInfo({ build }) {
      if (reference === null) {
        reference = build;
        return false;
      }
      if (build === reference || reloading) return false;
      reloading = true;
      reload();
      return true;
    },
    get reference() {
      return reference;
    },
  };
}
