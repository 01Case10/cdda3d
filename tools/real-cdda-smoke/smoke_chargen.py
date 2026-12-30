#!/usr/bin/env python3
"""Real-CDDA in-world smoke: chargen + movement over live IPC.

Drives the actual forked CDDA (curses build, `--frontend ipc`)
through Play Now character creation via a PTY, while the Rust
smoke-client (crates/proto/src/bin/smoke_client.rs) connects to
the IPC socket before chargen, captures Hello -> TileDefs ->
Snapshot, then sends movement keys as IPC Input events and
asserts the avatar position changes.

Why Play Now: with a fresh userdir there are no worlds, and
worldfactory::pick_world(show_prompt=false, empty_only=true)
calls make_new_world(false) — no world-name prompt at all.
(The Dec 16 stall at world-name edit was the Custom path,
show_worldgen_basic.) Play Now chargen is non-interactive
(newcharacter.cpp: type NOW/FULL_RANDOM skip the UI), so the
whole sequence is: wait for main-menu submenu -> 'd' -> wait
for the IPC client to prove in-world movement.

Usage:
  smoke_chargen.py --tree ~/workspace/cdda-real-0.I-1 \
      --client <path-to-smoke_client> \
      [--workdir ~/workspace/real-cdda-smoke/run] \
      [--seed 12345] [--timeout 900]

Exit 0 = PASS (client RESULT PASS), 1 = FAIL with screen dump.
Artifacts in workdir: client.log, screens.log, userdir/ (saves).
Requires pyte for screen scraping (pip install pyte); without
it, falls back to ANSI-stripped raw-stream marker search.
"""
import argparse
import fcntl
import os
import pty
import re
import select
import signal
import struct
import subprocess
import sys
import termios
import time

try:
    import pyte
except ImportError:
    pyte = None

ANSI = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07|\x1b[()][0-9A-B]")


class Screen:
    """pyte screen if available, else accumulated stripped text."""

    def __init__(self, cols=160, rows=50):
        self.cols, self.rows = cols, rows
        if pyte:
            self._screen = pyte.Screen(cols, rows)
            self._stream = pyte.Stream(self._screen)
        self._raw = b""

    def feed(self, data: bytes):
        if pyte:
            self._stream.feed(data.decode("utf-8", "replace"))
        else:
            self._raw = (self._raw + ANSI.sub(b"", data))[-200_000:]

    def text(self) -> str:
        if pyte:
            return "\n".join(line.rstrip() for line in self._screen.display)
        return self._raw.decode("utf-8", "replace")

    def dump(self, tag: str, log) -> None:
        log.write(f"===== screen: {tag} =====\n")
        for line in self.text().splitlines():
            if line.strip():
                log.write(line + "\n")
        log.flush()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--tree", required=True, help="applied CDDA tree with ./cataclysm")
    ap.add_argument("--client", required=True, help="smoke_client binary")
    ap.add_argument("--binary", default=None,
                    help="cataclysm binary (default <tree>/cataclysm); "
                         "cwd stays the tree so data/ resolves")
    ap.add_argument("--workdir", default=os.path.expanduser("~/workspace/real-cdda-smoke/run"))
    ap.add_argument("--seed", default="12345")
    ap.add_argument("--timeout", type=int, default=900, help="overall seconds")
    ap.add_argument("--moves", default="lljjhhkklljj")
    ap.add_argument("--min-moved", type=int, default=3)
    args = ap.parse_args()

    tree = os.path.abspath(os.path.expanduser(args.tree))
    workdir = os.path.abspath(os.path.expanduser(args.workdir))
    userdir = os.path.join(workdir, "userdir")
    sock = os.path.join(workdir, "s.sock")
    if len(sock) >= 100:
        print(f"FAIL socket path too long for sun_path: {sock}")
        return 1
    os.makedirs(userdir, exist_ok=True)
    if os.path.exists(sock):
        os.unlink(sock)

    t0 = time.time()
    deadline = t0 + args.timeout
    screens = open(os.path.join(workdir, "screens.log"), "w")
    client_log = open(os.path.join(workdir, "client.log"), "w")

    def note(msg):
        line = f"[{time.time() - t0:7.2f}s] {msg}"
        print(line, flush=True)
        screens.write(line + "\n")
        screens.flush()

    # IPC client first: it retries connect until the socket appears,
    # so Hello/TileDefs/Snapshot sequencing is captured from the start.
    client = subprocess.Popen(
        [os.path.abspath(os.path.expanduser(args.client)), sock,
         "--timeout-secs", str(args.timeout),
         "--moves", args.moves, "--min-moved", str(args.min_moved)],
        stdout=client_log, stderr=subprocess.STDOUT)
    note(f"smoke-client pid={client.pid} sock={sock}")

    screen = Screen()
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(tree)
        env = dict(os.environ, TERM="xterm-256color", LANG="C.UTF-8")
        binary = os.path.abspath(os.path.expanduser(args.binary)) if args.binary \
            else os.path.join(tree, "cataclysm")
        os.execve(binary,
                  ["cataclysm", "--frontend", "ipc", "--ipc-path", sock,
                   "--userdir", userdir, "--seed", args.seed, "--noverify",
                   "--datadir", os.path.join(tree, "data") + os.sep],
                  env)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 50, 160, 0, 0))
    note(f"cataclysm pid={pid} tree={tree} seed={args.seed}")

    def pump(sec: float) -> bool:
        """Read PTY for sec seconds. False if game exited."""
        end = time.time() + sec
        while time.time() < end:
            r, _, _ = select.select([fd], [], [], 0.2)
            if r:
                try:
                    data = os.read(fd, 65536)
                except OSError:
                    return False
                if not data:
                    return False
                screen.feed(data)
        return True

    def wait_marker(marker: str, timeout: float, tag: str) -> bool:
        end = min(deadline, time.time() + timeout)
        while time.time() < end:
            if marker in screen.text():
                note(f"marker {marker!r} seen ({tag})")
                screen.dump(tag, screens)
                return True
            if not pump(0.5):
                note("game exited while waiting for marker")
                screen.dump(tag + " (game exited)", screens)
                return False
        note(f"TIMEOUT waiting for {marker!r} ({tag})")
        screen.dump(tag + " (timeout)", screens)
        return False

    result = 1
    try:
        # Main menu: New Game submenu is open by default on a fresh
        # userdir; if not, 'n' opens it. Play Now (Default) = 'd'.
        if not wait_marker("Play Now!", 180, "main menu"):
            os.write(fd, b"n")
            note("sent 'n' (New Game)")
            if not wait_marker("Play Now!", 60, "new game submenu"):
                raise SystemExit(1)
        screen.dump("before Play Now", screens)
        os.write(fd, b"d")
        note("sent 'd' (Play Now! Default Scenario)")

        # Worldgen + data load on a Debug build is slow; the client
        # is the assertion. Pump the PTY (game blocks on a full PTY
        # buffer otherwise) and dump screens periodically.
        last_dump = time.time()
        while time.time() < deadline:
            if not pump(1.0):
                note("game exited before client finished")
                screen.dump("game exited", screens)
                break
            rc = client.poll()
            if rc is not None:
                note(f"smoke-client exited rc={rc}")
                screen.dump("client done", screens)
                result = 0 if rc == 0 else 1
                break
            if time.time() - last_dump > 30:
                screen.dump("periodic", screens)
                last_dump = time.time()
        else:
            note("overall timeout")
            screen.dump("overall timeout", screens)
    finally:
        if client.poll() is None:
            client.terminate()
            try:
                client.wait(timeout=5)
            except subprocess.TimeoutExpired:
                client.kill()
        try:
            os.kill(pid, signal.SIGTERM)
            _, status = os.waitpid(pid, 0)
            note(f"cataclysm stopped status={status}")
        except (ProcessLookupError, ChildProcessError):
            pass
        screens.close()
        client_log.close()

    print(f"{'PASS' if result == 0 else 'FAIL'} in {time.time() - t0:.1f}s; "
          f"artifacts in {workdir} (client.log, screens.log, userdir/)")
    return result


if __name__ == "__main__":
    sys.exit(main())
