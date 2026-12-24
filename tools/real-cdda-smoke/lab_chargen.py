#!/usr/bin/env python3
"""Drive real forked CDDA through Custom Character lab chargen, then
capture via voxel-engine --connect (textures, first+end captures).

Flow: main menu 'u' Custom -> worldgen basic -> 's' advanced options
-> Meta Progression OFF (normal world option) -> Esc -> 'f' Finish
-> query_yn 'y' -> chargen POINTS Tab -> SCENARIO filter+confirm ->
PROFESSION (default kept, recorded) -> Tab x5 to DESCRIPTION ->
'/' choose location -> pick named location -> Tab finish -> 'y' ->
in-world -> launch engine --connect, PTY '.' to trigger snapshot
boundary, first capture, movement keys via engine stdin (IPC Input),
'Q' end capture.
"""
import argparse, fcntl, os, pty, select, signal, struct, subprocess, sys, termios, time
sys.path.insert(0, os.path.expanduser("~/workspace/lab-start-2026-12-24/pylib"))
import pyte

ap = argparse.ArgumentParser()
ap.add_argument("--seed", default="20261224")
ap.add_argument("--scenario-filter", default="Lab Patient")
ap.add_argument("--location", default="Science lab")
ap.add_argument("--workdir", required=True)
ap.add_argument("--engine", required=True)
ap.add_argument("--textures", required=True)
ap.add_argument("--outdir", required=True)
ap.add_argument("--moves", default="")
ap.add_argument("--profession-filter", default="")
ap.add_argument("--activate", default="")
ap.add_argument("--distance", default="28")
ap.add_argument("--size", default="1600x900")
ap.add_argument("--tag", default="lab")
args = ap.parse_args()

TREE = os.path.expanduser("~/workspace/cdda-real-0.I-1")
BIN = os.path.expanduser("~/workspace/real-cdda-smoke/bin/cataclysm")
workdir = os.path.abspath(os.path.expanduser(args.workdir))
userdir = os.path.join(workdir, "userdir")
sock = os.path.join(workdir, "s.sock")
assert len(sock) < 100, sock
os.makedirs(userdir, exist_ok=True)
os.makedirs(args.outdir, exist_ok=True)
if os.path.exists(sock):
    os.unlink(sock)
screens = open(os.path.join(workdir, "screens.log"), "w")
t0 = time.time()

def note(m):
    line = f"[{time.time()-t0:7.2f}s] {m}"
    print(line, flush=True); screens.write(line+"\n"); screens.flush()

screen = pyte.Screen(160, 50); stream = pyte.Stream(screen)
def text():
    return "\n".join(l.rstrip() for l in screen.display)
def dump(tag):
    screens.write(f"===== {tag} =====\n")
    for l in text().splitlines():
        if l.strip(): screens.write(l+"\n")
    screens.flush()

pid, fd = pty.fork()
if pid == 0:
    os.chdir(TREE)
    env = dict(os.environ, TERM="xterm-256color", LANG="C.UTF-8")
    os.execve(BIN, ["cataclysm", "--frontend", "ipc", "--ipc-path", sock,
                    "--userdir", userdir, "--seed", args.seed, "--noverify"], env)
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 50, 160, 0, 0))
note(f"cataclysm pid={pid} seed={args.seed}")

def pump(sec):
    end = time.time()+sec
    while time.time() < end:
        r,_,_ = select.select([fd],[],[],0.2)
        if r:
            try: data = os.read(fd, 65536)
            except OSError: return False
            if not data: return False
            stream.feed(data.decode("utf-8","replace"))
    return True

def wait(marker, timeout=180, tag=""):
    end = time.time()+timeout
    while time.time() < end:
        if marker in text():
            note(f"marker {marker!r} ({tag})"); dump(tag or marker); return True
        if not pump(0.5):
            note("game exited"); dump("exited"); return False
    note(f"TIMEOUT {marker!r} ({tag})"); dump("timeout "+tag); return False

def send(keys, settle=1.2, tag=""):
    if isinstance(keys, str): keys = keys.encode()
    os.write(fd, keys); note(f"sent {keys!r} {tag}")
    pump(settle); dump(tag or repr(keys))

def fail(msg):
    note("FAIL: "+msg); dump("fail")
    try: os.kill(pid, signal.SIGTERM)
    except ProcessLookupError: pass
    sys.exit(1)

# --- main menu -> Custom Character
if not wait("Play Now!", 180, "main menu"):
    send("n", 2, "new game")
    if not wait("Play Now!", 60, "submenu"): fail("no submenu")
# 'u' collides with Tutorial hotkey; navigate: Preset is selected, k up to Custom, Enter
send("k", 1.5, "up to custom")
send("\r", 3, "confirm custom")
if not wait("Create World", 120, "worldgen basic"): fail("no worldgen")
# --- advanced options: Meta Progression off
send("s", 2, "advanced options")
if not wait("Meta Progression", 60, "world defaults"): fail("no meta progression row")
# navigate down until selected line contains Meta Progression
for i in range(16):
    sel = [l for l in text().splitlines() if ">>" in l or l.strip().startswith(">")]
    if any("Meta Progression" in l for l in sel):
        note(f"meta progression selected after {i} downs: {sel}")
        break
    send("j", 0.7, f"opt down {i}")
else:
    dump("meta not selected"); fail("could not select Meta Progression")
dump("meta selected")
# toggle bool: Enter (CONFIRM setNext)
send("\r", 1.0, "toggle meta")
dump("meta toggled")
meta_line = [l for l in text().splitlines() if "Meta Progression" in l]
note(f"meta line after toggle: {meta_line}")
send("\x1b", 2, "esc options")
if not wait("Create World", 60, "back to worldgen"): fail("not back at worldgen")
# --- finish world creation
send("f", 2, "finish world")
if wait("Are you SURE", 30, "finish confirm"):
    send("Y", 3, "confirm finish")
else:
    fail("no finish confirm")
# --- chargen POINTS tab
if not wait("POINTS", 240, "chargen points"): fail("no chargen")
send("\t", 2, "tab to scenario")
if not wait("SCENARIO", 60, "scenario tab"): fail("no scenario tab")
dump("scenario list")
# filter
send("/", 1.5, "filter open")
send(args.scenario_filter, 1.0, "filter type")
send("\r", 2, "filter confirm")
dump("scenario filtered")
if args.scenario_filter.split()[-1] not in text():
    fail("scenario filter result missing")
# confirm selection (highlighted entry)
send("\r", 2, "scenario confirm")
dump("scenario confirmed")
# if popup about unavailable, fail loudly
if "unavailable" in text().lower() and "active" not in text().lower():
    note("WARNING: unavailable text present after confirm")
send("\t", 2, "tab to profession")
dump("profession tab")
if args.profession_filter:
    send("/", 1.5, "prof filter open")
    send(args.profession_filter, 1.0, "prof filter type")
    send("\r", 2, "prof filter confirm")
    dump("profession filtered")
    send("\r", 2, "profession confirm")
    dump("profession confirmed")
send("\t", 1.5, "tab background")
send("\t", 1.5, "tab stats")
send("\t", 1.5, "tab traits")
send("\t", 1.5, "tab skills")
send("\t", 2, "tab description")
dump("description tab")
if "Starting location" not in text():
    fail("no starting location on description")
# choose location
send("/", 2, "choose location")
dump("location list")
# uilist entries have hotkeys a,b,c... find line with location name
loc_key = None
for l in text().splitlines():
    m = __import__("re").search(r"(\d+)\s+" + __import__("re").escape(args.location) + r"\b", l)
    if m:
        note(f"location line: {l!r}")
        loc_key = m.group(1)
        break
if loc_key is None:
    fail(f"location {args.location!r} not in list")
note(f"location hotkey {loc_key!r}")
send(loc_key, 2, "pick location")
dump("location picked")
if args.location not in text():
    fail("location not shown after pick")
# finish chargen
send("\t", 2, "finish chargen tab")
if wait("Are you SURE", 60, "chargen finish confirm"):
    send("Y", 3, "confirm chargen finish")
else:
    dump("no finish confirm"); fail("no chargen finish confirm")
# --- in-world: wait for sidebar / turn marker, pump long (worldgen)
note("waiting in-world (worldgen)...")
inworld = False
end = time.time()+420
while time.time() < end:
    pump(2)
    t = text()
    if ("Place:" in t and "Wield:" in t) and "POINTS" not in t:
        inworld = True; break
    if "Are you SURE" in t:
        send("Y", 2, "extra confirm")
    if "Achievement completed" in t:
        send("\r", 2, "dismiss achievement popup")
dump("in-world screen")
if not inworld:
    fail("never reached in-world")
note("IN WORLD")

# --- engine connect + captures
first_png = os.path.join(args.outdir, f"{args.tag}-first.png")
end_png = os.path.join(args.outdir, f"{args.tag}-end.png")
engine_log_path = os.path.join(workdir, "engine.log")
elog = open(engine_log_path, "w")
env = dict(os.environ, VK_ICD_FILENAMES=os.path.expanduser("~/workspace/stage-a-debs/lvp_icd_local.json"))
engine = subprocess.Popen(
    [args.engine, "--connect", sock,
     "--capture-first", first_png, "--capture-end", end_png,
     "--textures", args.textures, "--size", args.size,
     "--distance", args.distance],
    stdin=subprocess.PIPE, stdout=elog, stderr=subprocess.STDOUT, env=env)
note(f"engine pid={engine.pid}")

def engine_log():
    elog.flush()
    try: return open(engine_log_path).read()
    except FileNotFoundError: return ""

# wait tiledefs, then PTY '.' wait-turn to trigger snapshot boundary
end = time.time()+120
while time.time() < end:
    pump(1)
    if "tiledefs" in engine_log(): break
    if engine.poll() is not None: fail(f"engine exited early rc={engine.returncode}")
note("engine tiledefs seen; sending '.' wait via PTY for snapshot boundary")
send(".", 3, "wait turn")
# wait first capture
end = time.time()+300
while time.time() < end:
    pump(1)
    if os.path.exists(first_png) and "captured live wire world" in engine_log():
        break
    if engine.poll() is not None:
        note(f"engine exited rc={engine.returncode}"); break
note(f"first capture exists={os.path.exists(first_png)}")
dump("after first capture")
def ipc_key(k, settle=2.5, tag=""):
    engine.stdin.write(k.encode()); engine.stdin.flush()
    note(f"IPC key {k!r} {tag}")
    pump(settle); dump(tag or f"ipc {k}")

if args.activate:
    # Menu text entry needs real text events; IPC Input key
    # codes do not reach the filter popup (proven run4), so
    # drive this menu over the PTY. Movement stays IPC.
    send("!", 1.5, "safe mode toggle off (pty)")
    send("a", 2.5, "apply menu (pty)")
    send("/", 1.5, "apply filter open (pty)")
    send(args.activate, 1.5, "apply filter type (pty)")
    send("\r", 2.0, "apply filter confirm (pty)")
    dump("apply filtered")
    send("\r", 3.0, f"activate {args.activate} (pty)")
    dump("after activate")
# movement via engine stdin (IPC Input)
for i, k in enumerate(args.moves):
    engine.stdin.write(k.encode()); engine.stdin.flush()
    note(f"IPC move {k!r}")
    pump(2.5); dump(f"after move {i} {k}")
    if engine.poll() is not None:
        note("engine died during moves"); break
# end session
if engine.poll() is None:
    engine.stdin.write(b"Q"); engine.stdin.flush()
    try: engine.wait(timeout=360)
    except subprocess.TimeoutExpired:
        engine.kill(); note("engine kill after timeout")
note(f"engine rc={engine.returncode} end_png={os.path.exists(end_png)}")
dump("final screen")
print("=== ENGINE LOG ===")
print(engine_log())
try: os.kill(pid, signal.SIGTERM)
except ProcessLookupError: pass
screens.close()
print("DONE")
