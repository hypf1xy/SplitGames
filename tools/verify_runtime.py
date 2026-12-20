#!/usr/bin/env python3
import select
import argparse, json, os, subprocess, sys, tempfile, time

def run_in_ns(slot, code, timeout=8):
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8") as ef:
        json.dump({"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8"}, ef)
        efp = ef.name
    os.chmod(efp, 0o600)
    try:
        return subprocess.run(
            ["sudo", "-n", "/usr/local/sbin/split-netexec", str(slot), efp, "/usr/bin/python3", "-c", code],
            capture_output=True, text=True, timeout=timeout,
        )
    finally:
        try: os.unlink(efp)
        except OSError: pass

def check_mounts():
    base = os.path.realpath(os.path.expanduser("~/.local/share/split-screen/tmp")) + os.sep
    stale = []
    for ln in open("/proc/mounts", encoding="utf-8"):
        ps = ln.split()
        if len(ps) >= 3 and ps[2] == "fuse.fuse-overlayfs":
            mp = ps[1].replace("\\040", " ")
            if mp.startswith(base): stale.append(mp)
    print(f"[mounts] stale fuse-overlayfs: {len(stale)}")
    for s in stale: print("  -", s)
    return not stale

def check_netns():
    ok = True
    r_wan = run_in_ns(1, "import socket; s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM); s.connect(('1.1.1.1',53)); print('LEAK')")
    if r_wan.returncode != 0 and "LEAK" not in r_wan.stdout:
        print("[netns] WAN/default-route isolation: OK")
    else:
        print("[netns] FAIL: split-p1 reached external route:", r_wan.stdout, r_wan.stderr)
        ok = False

    r_lan = run_in_ns(1, "import socket; s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM); s.connect(('192.168.1.1',53)); print('LEAK')")
    if r_lan.returncode != 0 and "LEAK" not in r_lan.stdout:
        print("[netns] host LAN (192.168.1.1) isolation: OK")
    else:
        print("[netns] FAIL: split-p1 reached host LAN:", r_lan.stdout, r_lan.stderr)
        ok = False

    p2_code = "import socket; s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM); s.setsockopt(socket.SOL_SOCKET,socket.SO_BROADCAST,1); s.settimeout(4); s.bind(('0.0.0.0',47599)); print('READY',flush=True); d,a=s.recvfrom(64); print(d.decode(),a[0],flush=True)"
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8") as ef:
        json.dump({"PATH": "/usr/bin:/bin"}, ef); efp = ef.name
    os.chmod(efp, 0o600)
    try:
        p2 = subprocess.Popen(["sudo", "-n", "/usr/local/sbin/split-netexec", "2", efp, "/usr/bin/python3", "-c", p2_code], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        if p2.stdout is not None and select.select([p2.stdout], [], [], 3.0)[0]:
            p2.stdout.readline()
        r_tx = run_in_ns(1, "import socket; s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM); s.setsockopt(socket.SOL_SOCKET,socket.SO_BROADCAST,1); s.sendto(b'split-ok',('255.255.255.255',47599))")
        out, err = p2.communicate(timeout=6)
        if r_tx.returncode == 0 and "split-ok 10.200.1.1" in out:
            print("[netns] broadcast P1->P2 (br-split): OK")
        else:
            print("[netns] FAIL broadcast:", out, err, r_tx.stderr)
            ok = False
    finally:
        try: os.unlink(efp)
        except OSError: pass

    p1_drop = "import socket; s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM); s.settimeout(1.2); s.bind(('127.0.0.11',47598)); s.sendto(b'x',('127.0.0.11',47598));\ntry:\n s.recvfrom(8); print('DROP_FAIL')\nexcept socket.timeout:\n print('DROP_OK')"
    r_drop = run_in_ns(1, p1_drop)
    if "DROP_OK" in r_drop.stdout:
        print("[netns] loopback 127.0.0.11 DROP: OK")
    else:
        print("[netns] FAIL 127.0.0.11 DROP:", r_drop.stdout, r_drop.stderr)
        ok = False
    return ok

def check_uinput():
    try:
        from evdev import UInput, AbsInfo, ecodes as e
    except Exception as ex:
        print("[uinput] python-evdev missing:", ex)
        return False
    cap = {
        e.EV_KEY: [e.BTN_A, e.BTN_B, e.BTN_X, e.BTN_Y],
        e.EV_ABS: [(e.ABS_X, AbsInfo(0, -32768, 32767, 16, 128, 0)), (e.ABS_Y, AbsInfo(0, -32768, 32767, 16, 128, 0))],
    }
    before = len(json.loads(subprocess.check_output([os.path.expanduser("~/.local/bin/split-wrap"), "--list"], text=True)))
    with UInput(cap, name="SplitGames Virtual Test Pad", bustype=0x03, vendor=0x045e, product=0x028e):  # ty: ignore[invalid-argument-type]
        time.sleep(0.5)
        after = len(json.loads(subprocess.check_output([os.path.expanduser("~/.local/bin/split-wrap"), "--list"], text=True)))
    ok = (after == before + 1)
    print(f"[uinput] pads before={before} after={after} -> {'OK' if ok else 'FAIL'}")
    return ok

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--uinput", action="store_true", help="Also test virtual gamepad hotplug via /dev/uinput")
    args = ap.parse_args()
    ok_mounts = check_mounts()
    ok_netns = check_netns()
    ok = ok_mounts and ok_netns
    if args.uinput:
        ok = check_uinput() and ok
    sys.exit(0 if ok else 1)

if __name__ == "__main__":
    main()
