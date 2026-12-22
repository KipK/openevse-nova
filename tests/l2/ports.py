"""Free host ports for the emulated chains."""
import socket

_given: set[int] = set()


def free_port() -> int:
    """A free TCP port of 127.0.0.1, never the same twice in one run. A chain picks its five or six ports before anything
    listens on them, and the system may hand out a port again as soon as the probe socket is closed: two servers then
    shared a number, and `en low` was answered by the simulator's HTTP server (nightly 51042380680)."""
    while True:
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        if port not in _given:
            _given.add(port)
            return port
