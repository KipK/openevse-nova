"""L2: an update while a badge's permission is active (change `m4-rfid`, task 4.1; spec `rfid-access` "Update or
power cut"): the charge is paused, since an update is refused during a charge, the test image uploads itself into the
other slot, restarts, and the permission is gone.

L2 evidence only. Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1 and `curl`, esp32s3 only.
"""
import os
from pathlib import Path

import pytest

from console_support import api, emu_log, relay_len
from rfid_support import (MIN_OFF_MS, access, assert_nothing_starts, charge, kind, ready_again, rfid_unit,
                          wait_access, wait_banner)
from test_http import wait_until
from test_ota import OTA_0, _image_len, _login, curl_upload

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]


class _Emu:
    """What `test_ota`'s upload helpers need of a unit."""

    def __init__(self, unit):
        self.port = unit["port"]


def test_scenario_an_update_ends_the_permission(request):
    with rfid_unit(request.node.name, emu_timeout="1800s") as unit:
        merged = Path(os.environ["NOVA_L2_IMAGE"]).read_bytes()[OTA_0:]
        app = unit["workdir"] / "app.bin"
        app.write_bytes(merged[:_image_len(merged)])

        charge(unit)
        status, doc = api(unit, "POST", "/api/v1/commands/pause", {})
        assert status == 200, (status, doc)
        wait_until(lambda: kind(unit) == "paused", timeout_s=90, what="the pause", step_s=0.3)
        assert access(unit) == "granted"
        # From before the upload: an `$FE` of the new boot's first frames shows too.
        banners, start = emu_log(unit).count("nova-esp32 "), relay_len(unit)
        result = curl_upload(_Emu(unit), app, unit["workdir"], token=_login(_Emu(unit)), retry_busy=True)
        assert result.get("status") == 202, result
        wait_banner(unit, banners, 300)
        ready_again(unit)
        wait_access(unit, "waiting")
        assert_nothing_starts(unit, start, MIN_OFF_MS)
        charge(unit)
