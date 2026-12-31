"""L2: the firmware/esp32 configuration storage and `config` task (change m1-firmware-integration,
task 2.4, design D5, D7, D8) on `nvs` images written by `tools/nova-nvs`.

Each test copies the merged image of NOVA_L2_IMAGE, writes a `nova-nvs` image at the `nvs` offset of
`partitions/min_spiffs.csv` (as `build.sh --nvs` does) and boots it in esp-emu alone: no relay and no
simulator, since only the console log is checked. Switched on by `NOVA_L2_CONFIG=1` (ci-run.sh sets it for
`nova` images). L2 evidence only: nothing here is hardware-verified.
"""
import os
import re
import shutil
from pathlib import Path

import pytest

from nvs_support import boot as _boot, copy_with_nvs, nova_nvs_image, nvs_row

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_CONFIG") != "1", reason="NOVA_L2_CONFIG not set")


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="module")
def image() -> Path:
    path = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if not path.is_file():
        _missing(f"firmware image not found: {path} (set NOVA_L2_IMAGE)")
    if shutil.which("esp-emu") is None:
        _missing("esp-emu not on PATH")
    if shutil.which("cargo") is None:
        _missing("cargo not on PATH (needed to run tools/nova-nvs)")
    return path


@pytest.fixture(scope="module")
def chip(image: Path) -> str:
    return os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in image.name else "esp32")


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "config"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def _flash_with(image: Path, workdir: Path, name: str, args: list[str]) -> Path:
    """A copy of the merged image with a `nova-nvs provision <args>` image at the nvs offset."""
    return copy_with_nvs(image, workdir, name, nova_nvs_image(workdir, name, args))


def test_scenario_commissioned_unit_boots_off_and_claimed(image, chip, workdir):
    """Installer, user (Off) and credentials records: the unit boots commissioned, Off and claimed, with the
    records loaded before core 1 starts and the map writable."""
    flash = _flash_with(image, workdir, "commissioned",
                        ["--installer-max-ma", "16000", "--phases", "1", "--user-off"])
    text = _boot(chip, flash, workdir / "commissioned.log", "--timeout", "20s",
                 "--exit-on", "nova_esp32::heap: HEAP control-started")
    assert re.search(r"config: commissioned=true installer_max_ma=16000 pin=Claimed mode=Off "
                     r"storage=writable", text), "no commissioned/Off/claimed boot line"
    for key in ("User", "Installer", "Credentials"):
        assert f"config: {key} Loaded" in text, f"{key} record not loaded"
    # Read before core 1 starts (design D2).
    assert text.index("config: Credentials Loaded") < text.index("HEAP control-started")


def test_scenario_user_record_stored_at_run_time_and_read_back(image, chip, workdir):
    """A commissioned unit without a user record boots Off (m1-config D4) and the config task stores that Off
    at run time through `ParkedFlash` while core 1 runs the control turn; after a reboot of the saved flash the
    record loads and nothing is written again."""
    if chip == "esp32":
        pytest.skip("esp32 emu image: esp-emu blocks core 0 in the Wi-Fi setup, so the config task never runs")
    flash = _flash_with(image, workdir, "no-user", ["--installer-max-ma", "16000", "--phases", "1"])
    first = _boot(chip, flash, workdir / "no-user-boot1.log", "--timeout", "60s",
                  "--exit-on", "config: UserStored", "--save-state")
    assert "config: User Absent" in first
    assert "config: task running, storage writable" in first
    assert "control: running on core" in first, "control turn not running"
    assert "config: UserStored" in first, "the user record was not stored"
    second = _boot(chip, flash, workdir / "no-user-boot2.log", "--timeout", "8s")
    assert re.search(r"config: commissioned=true installer_max_ma=16000 pin=Claimed mode=Off", second)
    assert "config: User Loaded" in second, "the stored user record did not survive the reboot"
    assert "config: task running" in second
    assert "config: UserStored" not in second, "the record was written again after the reboot"


def test_scenario_unit_with_eight_topics_is_not_rewritten(image, chip, workdir):
    """m5-overrun-signal 6.5: an MQTT record with the eight measurement topics and no overrun signal, as every unit
    had it before that input, loads and no byte of `nvs` changes, past the time of the image mark."""
    if chip == "esp32":
        pytest.skip("esp32 emu image: esp-emu blocks core 0 in the Wi-Fi setup, so the config task never runs")
    named = ("grid-power", "grid-current-l1", "grid-current-l2", "grid-current-l3", "grid-voltage")
    topics = [a for name in named for a in (f"--mqtt-{name}-topic", f"nova/meter/{name}")]
    topics += [a for name in ("grid_power_limit", "battery_power", "solar_power")
               for a in ("--mqtt-topic", f"{name}=nova/meter/{name}")]
    flash = _flash_with(image, workdir, "eight-topics",
                        ["--installer-max-ma", "16000", "--phases", "1", "--user-off", "--mqtt-host", "10.0.2.1",
                         "--mqtt-client-id", "nova-l2", "--mqtt-base-topic", "nova/l2", *topics])
    offset, size = nvs_row()
    before = flash.read_bytes()[offset:offset + size]
    text = _boot(chip, flash, workdir / "eight-topics.log", "--timeout", "45s", "--save-state")
    assert "config: Mqtt Loaded" in text, "the MQTT record did not load"
    assert "config: task running, storage writable" in text
    assert flash.read_bytes()[offset:offset + size] == before, "`nvs` was written"
