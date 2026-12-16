"""Hand tool, not a test: boots the chain of `test_reset.chain_unit` (simulator behind `nova-rapi-relay --augment`,
esp-emu with the `test` esp32s3 image, a commissioned and claimed unit in mode Normal with a vehicle plugged in and
asking for charge) and holds it until Ctrl-C, so a person or an agent can run the debug-console recipe of
`tests/l2/README.md` by hand against it. It prints `READY <port>`: the unit's port 80 is forwarded to
127.0.0.1:<port>, and the unit only answers the station address `10.0.2.2` as its `Host`.

    cd tests/l2 && .venv/bin/python hold_unit.py [<merged test esp32s3 image>] [--limit-ma 16000] [--timeout 3000s]

The image defaults to `firmware/esp32/dist/nova-test-esp32s3.merged.bin` (`firmware/esp32/build.sh test esp32s3`).
Needs the tools of `ci-run.sh nova` (esp-emu on PATH, Docker, cargo for the `nvs` image). The unit's installer PIN
is `nvs_support.TEST_PIN`. L2 only: an emulated chip and a simulated controller. Logs in `artifacts/hold-unit/`.
"""
import argparse
import os
import sys
import time
from pathlib import Path

# `test_smoke_chain` reads this at import: the button presses and the heartbeat need the relay's `--augment`.
os.environ.setdefault("NOVA_L2_AUGMENT", "1")
from nvs_support import TEST_PIN  # noqa: E402
from test_reset import chain_unit  # noqa: E402

HERE = Path(__file__).resolve().parent


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("image", nargs="?", type=Path,
                        default=HERE.parents[1] / "firmware" / "esp32" / "dist" / "nova-test-esp32s3.merged.bin")
    parser.add_argument("--limit-ma", type=int, default=16_000, help="installer maximum and user limit (mA)")
    parser.add_argument("--timeout", default="3000s", help="esp-emu exits when it runs out (its --timeout)")
    args = parser.parse_args()
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", HERE / "artifacts")) / "hold-unit"
    with chain_unit(args.image, workdir, emu_timeout=args.timeout, limit_ma=args.limit_ma) as unit:
        print(f"READY {unit['port']}  (Host 10.0.2.2, installer PIN {TEST_PIN}, logs in {workdir})", flush=True)
        try:
            while unit["emu"].poll() is None:
                time.sleep(2)
            print("esp-emu exited", flush=True)
        except KeyboardInterrupt:
            pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
