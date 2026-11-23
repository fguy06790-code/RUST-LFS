#!/usr/bin/env python3
"""
live_watch.py — Live Ubuntu Terminal Mirror & Auto-Error Watcher for Seal Linux LFS Builds.

Modes:
  1. Run a command in a live interactive PTY while mirroring clean terminal output + BLFS logs:
       python3 tools/live_watch.py -- sudo ./build-lfs-plasma-all-in-one.sh ...
  2. Watch live terminal & BLFS logs until an error or completion occurs (for instant agent wakeup):
       python3 tools/live_watch.py --watch
  3. Print current live terminal tail, BLFS progress, and any detected error:
       python3 tools/live_watch.py --status
"""

import argparse
import collections
import fcntl
import glob
import json
import os
import pty
import re
import select
import shutil
import signal
import struct
import sys
import termios
import time
import tty

LOG_PATH = "/tmp/seal-live-terminal.log"
STATUS_PATH = "/tmp/seal-live-status.json"
ERROR_PATH = "/tmp/seal-live-error.txt"
LFS_ROOT = "/mnt/lfs"

ANSI_RE = re.compile(r"\x1b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\x07]*\x07|[@-Z\\-_])")
ERR_RE = re.compile(
    r"(make: \*\*\* \[.*\] Error \d+|error: \[lfs-aio\]|ERROR 404:|FAILED:|"
    r"No such file or directory|Temporary failure in name resolution|fatal error:)"
)
MAKE_TARGET_RE = re.compile(r"make: \*\*\* \[Makefile:\d+: ([^\]]+)\] Error (\d+)")


def strip_ansi(text: str) -> str:
    text = ANSI_RE.sub("", text)
    # Collapse carriage-return spinner/progress bar redraws to final segment per line
    cleaned = []
    for raw_line in text.splitlines():
        if "\r" in raw_line:
            parts = [p for p in raw_line.split("\r") if p.strip()]
            raw_line = parts[-1] if parts else ""
        cleaned.append(raw_line)
    return "\n".join(cleaned)


def inspect_blfs() -> dict:
    info = {"done": 0, "total": 0, "current": None, "latest_log": None, "latest_log_tail": []}
    sdir = os.path.join(LFS_ROOT, "blfs_root", "scripts")
    wdir = os.path.join(LFS_ROOT, "blfs_root", "work")
    if not os.path.isdir(sdir):
        return info
    scripts = sorted(os.path.basename(p) for p in glob.glob(os.path.join(sdir, "*")) if os.path.isfile(p))
    done = [s for s in scripts if os.path.exists(os.path.join(wdir, s))]
    rem = [s for s in scripts if not os.path.exists(os.path.join(wdir, s))]
    info["done"] = len(done)
    info["total"] = len(scripts)
    info["current"] = rem[0] if rem else "COMPLETE"
    ldir = os.path.join(wdir, "logs")
    if os.path.isdir(ldir):
        logs = sorted(glob.glob(os.path.join(ldir, "*")), key=os.path.getmtime, reverse=True)
        if logs:
            info["latest_log"] = logs[0]
            try:
                lines = open(logs[0], errors="replace").read().splitlines()
                info["latest_log_tail"] = lines[-35:]
            except OSError:
                pass
    return info


def write_status(state: dict) -> None:
    tmp = STATUS_PATH + ".tmp"
    try:
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(state, f, indent=2)
        os.replace(tmp, STATUS_PATH)
    except OSError:
        pass


def set_winsize(fd: int, src_fd: int) -> None:
    try:
        ws = fcntl.ioctl(src_fd, termios.TIOCGWINSZ, b"\x00" * 8)
        fcntl.ioctl(fd, termios.TIOCSWINSZ, ws)
    except OSError:
        pass


def run_wrapped(cmd: list[str]) -> int:
    for p in (LOG_PATH, STATUS_PATH, ERROR_PATH):
        try:
            os.remove(p)
        except OSError:
            pass

    start_ts = time.time()
    recent_lines: collections.deque[str] = collections.deque(maxlen=60)
    line_buf = ""
    last_status_ts = 0.0
    detected_err = None

    log_f = open(LOG_PATH, "w", encoding="utf-8", buffering=1)
    log_f.write(f"=== Seal Live Terminal Started: {time.strftime('%Y-%m-%d %H:%M:%S')} ===\n")
    log_f.write(f"=== Command: {' '.join(cmd)} ===\n")

    master_fd, slave_fd = pty.openpty()
    stdin_is_tty = os.isatty(sys.stdin.fileno())
    if stdin_is_tty:
        set_winsize(master_fd, sys.stdin.fileno())

    pid = os.fork()
    if pid == 0:
        log_f.close()
        os.setsid()
        fcntl.ioctl(slave_fd, termios.TIOCSCTTY, 0)
        os.dup2(slave_fd, 0)
        os.dup2(slave_fd, 1)
        os.dup2(slave_fd, 2)
        os.close(master_fd)
        os.close(slave_fd)
        os.execvp(cmd[0], cmd)

    os.close(slave_fd)
    old_tty = None
    if stdin_is_tty:
        old_tty = termios.tcgetattr(sys.stdin.fileno())
        tty.setraw(sys.stdin.fileno())

        def on_winch(_sig, _frame):
            set_winsize(master_fd, sys.stdin.fileno())

        signal.signal(signal.SIGWINCH, on_winch)

    write_status({
        "state": "running",
        "pid": pid,
        "cmd": cmd,
        "started_at": start_ts,
        "updated_at": start_ts,
        "exit_code": None,
        "error": None,
        "blfs": inspect_blfs(),
        "tail": [],
    })

    try:
        while True:
            rfds = [master_fd]
            if stdin_is_tty:
                rfds.append(sys.stdin.fileno())
            try:
                ready, _, _ = select.select(rfds, [], [], 1.0)
            except InterruptedError:
                continue

            if stdin_is_tty and sys.stdin.fileno() in ready:
                try:
                    user_bytes = os.read(sys.stdin.fileno(), 1024)
                    if user_bytes:
                        os.write(master_fd, user_bytes)
                except OSError:
                    pass

            if master_fd in ready:
                try:
                    data = os.read(master_fd, 4096)
                except OSError:
                    break
                if not data:
                    break
                os.write(sys.stdout.fileno(), data)
                sys.stdout.flush()

                text = data.decode("utf-8", errors="replace")
                line_buf += text
                while "\n" in line_buf:
                    raw_line, line_buf = line_buf.split("\n", 1)
                    clean = strip_ansi(raw_line).strip()
                    if clean:
                        log_f.write(clean + "\n")
                        recent_lines.append(clean)
                        if ERR_RE.search(clean) and not clean.startswith("[dry-run]"):
                            detected_err = clean

            now = time.time()
            if now - last_status_ts >= 3.0:
                last_status_ts = now
                write_status({
                    "state": "running",
                    "pid": pid,
                    "cmd": cmd,
                    "started_at": start_ts,
                    "updated_at": now,
                    "elapsed_sec": int(now - start_ts),
                    "exit_code": None,
                    "error": detected_err,
                    "blfs": inspect_blfs(),
                    "tail": list(recent_lines)[-30:],
                })
    finally:
        if old_tty is not None:
            termios.tcsetattr(sys.stdin.fileno(), termios.TCSADRAIN, old_tty)
        os.close(master_fd)

    _, wait_status = os.waitpid(pid, 0)
    rc = os.waitstatus_to_exitcode(wait_status)
    end_ts = time.time()
    blfs = inspect_blfs()

    # Check if a specific BLFS target failed
    fail_log_tail = blfs.get("latest_log_tail", [])
    for line in reversed(list(recent_lines)):
        m = MAKE_TARGET_RE.search(line)
        if m:
            target = m.group(1)
            tlog = os.path.join(LFS_ROOT, "blfs_root", "work", "logs", target)
            if os.path.isfile(tlog):
                fail_log_tail = open(tlog, errors="replace").read().splitlines()[-45:]
                blfs["failed_target"] = target
                blfs["failed_log"] = tlog
            break

    final_state = "success" if rc == 0 else "error"
    status_obj = {
        "state": final_state,
        "pid": pid,
        "cmd": cmd,
        "started_at": start_ts,
        "updated_at": end_ts,
        "elapsed_sec": int(end_ts - start_ts),
        "exit_code": rc,
        "error": detected_err or (f"Command exited with code {rc}" if rc != 0 else None),
        "blfs": blfs,
        "tail": list(recent_lines)[-40:],
    }
    write_status(status_obj)
    log_f.write(f"=== Seal Live Terminal Exited (code={rc}) at {time.strftime('%Y-%m-%d %H:%M:%S')} ===\n")
    log_f.close()

    if rc != 0:
        with open(ERROR_PATH, "w", encoding="utf-8") as ef:
            ef.write(f"EXIT_CODE={rc}\nERROR={status_obj['error']}\n\n")
            ef.write("=== TERMINAL TAIL ===\n")
            ef.write("\n".join(status_obj["tail"]) + "\n\n")
            if fail_log_tail:
                ef.write(f"=== BLFS LOG TAIL ({blfs.get('failed_log') or blfs.get('latest_log')}) ===\n")
                ef.write("\n".join(fail_log_tail) + "\n")

    return rc


def print_status() -> int:
    if os.path.isfile(STATUS_PATH):
        st = json.load(open(STATUS_PATH, encoding="utf-8"))
        print(f"State   : {st.get('state')} (exit={st.get('exit_code')}, elapsed={st.get('elapsed_sec', 0)}s)")
        blfs = st.get("blfs") or inspect_blfs()
        print(f"BLFS    : {blfs.get('done')}/{blfs.get('total')} done (current: {blfs.get('current')})")
        if st.get("error"):
            print(f"Error   : {st.get('error')}")
        print("\n=== Live Terminal Tail ===")
        for line in (st.get("tail") or [])[-25:]:
            print(" ", line)
        if st.get("state") == "error" and os.path.isfile(ERROR_PATH):
            print("\n" + open(ERROR_PATH, errors="replace").read())
        return 0 if st.get("state") != "error" else 1
    else:
        blfs = inspect_blfs()
        print("No live_watch session active yet.")
        print(f"BLFS on disk: {blfs.get('done')}/{blfs.get('total')} done (next: {blfs.get('current')})")
        return 0


def watch_until_event(poll_sec: float = 4.0) -> int:
    """Wait until a wrapped run starts and finishes (error or success), then print full report."""
    seen_running = False
    last_started_at = 0.0
    if os.path.isfile(STATUS_PATH):
        try:
            old = json.load(open(STATUS_PATH, encoding="utf-8"))
            if old.get("state") == "running":
                seen_running = True
                last_started_at = old.get("started_at", 0.0)
            else:
                last_started_at = old.get("started_at", 0.0)
        except Exception:
            pass

    while True:
        if os.path.isfile(STATUS_PATH):
            try:
                st = json.load(open(STATUS_PATH, encoding="utf-8"))
            except Exception:
                time.sleep(poll_sec)
                continue
            started = st.get("started_at", 0.0)
            state = st.get("state")
            if state == "running":
                seen_running = True
                last_started_at = started
            elif (seen_running or started > last_started_at) and state in ("error", "success"):
                print(f"=== LIVE WATCH EVENT: {state.upper()} (exit={st.get('exit_code')}) ===")
                print_status()
                return 0 if state == "success" else 1
        time.sleep(poll_sec)


def main() -> int:
    ap = argparse.ArgumentParser(description="Live Ubuntu terminal mirror & auto-error watcher")
    ap.add_argument("--status", action="store_true", help="Print live status snapshot")
    ap.add_argument("--watch", action="store_true", help="Block until next build error or completion")
    ap.add_argument("cmd", nargs=argparse.REMAINDER, help="Command to run (after --)")
    args = ap.parse_args()

    if args.status:
        return print_status()
    if args.watch:
        return watch_until_event()

    cmd = args.cmd
    if cmd and cmd[0] == "--":
        cmd = cmd[1:]
    if not cmd:
        ap.print_help()
        return 2
    return run_wrapped(cmd)


if __name__ == "__main__":
    sys.exit(main())
