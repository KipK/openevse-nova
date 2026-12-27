"""CLI: python -m nova_rapi_relay --esp H:P --evse H:P --control 127.0.0.1:P [--log FILE] [--strict] [--augment]"""
from __future__ import annotations

import argparse
import asyncio
import sys

from .relay import FR_BOOT_DELAY_S, Relay


def hostport(text: str) -> tuple[str, int]:
    host, _, port = text.rpartition(":")
    if not host or not port.isdigit():
        raise argparse.ArgumentTypeError(f"expected HOST:PORT, got {text!r}")
    return host, int(port)


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="nova-rapi-relay", description=__doc__)
    p.add_argument("--esp", type=hostport, required=True, help="firmware-side UART TCP server")
    p.add_argument("--evse", type=hostport, required=True, help="controller simulator TCP server")
    p.add_argument("--control", type=hostport, default=("127.0.0.1", 5558),
                   help="control interface (127.0.0.1 only; default 127.0.0.1:5558)")
    p.add_argument("--log", help="frame log file (appended)")
    p.add_argument("--strict", action="store_true", help="emulate real-controller framing")
    p.add_argument("--augment", action="store_true",
                   help="emulate controller features the simulator lacks ($SY $GY $SV $SB $FF); needs --strict")
    p.add_argument("--fr-boot-delay", type=float, default=FR_BOOT_DELAY_S, metavar="S",
                   help="--augment: seconds from a `$FR` to the simulated reboot's `$AB` (default %(default)s; the "
                        "simulator emits none); a negative value turns it off")
    p.add_argument("--no-button", action="store_true",
                   help="--augment: a controller without a front button, as the 9.x Wi-Fi builds: `$FF B` gets `$NK`")
    args = p.parse_args(argv)
    if args.augment and not args.strict:
        p.error("--augment needs --strict")
    if args.no_button and not args.augment:
        p.error("--no-button needs --augment")
    if args.control[0] not in ("127.0.0.1", "localhost"):
        p.error("--control must bind 127.0.0.1 (no authentication on the control port)")

    async def run() -> None:
        relay = Relay(args.esp, args.evse, args.control, args.log, args.strict, args.augment,
                      fr_boot_delay_s=None if args.fr_boot_delay < 0 else args.fr_boot_delay,
                      button=not args.no_button)
        await relay.start()
        print(f"nova-rapi-relay: control on 127.0.0.1:{relay.control_port}, strict={'on' if args.strict else 'off'} augment={'on' if args.augment else 'off'}",
              flush=True)
        await asyncio.Event().wait()

    try:
        asyncio.run(run())
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
