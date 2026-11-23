#!/usr/bin/env python3
"""Sanitize jhalfs-generated BLFS scripts for unattended chroot builds."""

import glob
import os
import re
import sys

START_RE = re.compile(r"^\s*(?:/usr/sbin/|/sbin/)?(?:groupadd|useradd|usermod)\b")
SYS_RE = re.compile(
    r"^\s*(?:/usr/bin/|/bin/)?systemctl\s+(?:start|restart|reload|stop|daemon-reload)\b"
)
LDAP_RE = re.compile(r"^\s*ldapsearch\b")


def sanitize_dir(scripts_dir: str, blfs_ver: str) -> int:
    count = 0
    for path in sorted(glob.glob(os.path.join(scripts_dir, "*"))):
        if not os.path.isfile(path):
            continue
        raw = open(path, "r", errors="replace").read()
        if blfs_ver:
            raw = raw.replace("/patches/blfs/svn/", f"/patches/blfs/{blfs_ver}/")
            raw = raw.replace("/blfs/downloads/systemd/", f"/blfs/downloads/{blfs_ver}-systemd/")
        lines = raw.splitlines(True)
        out = []
        in_guard = False
        for line in lines:
            s = line.strip()
            if "**EDITME" in line and not s.startswith("#"):
                out.append("# [seal-chroot-skip] " + line)
                continue
            if in_guard:
                if s.endswith("\\"):
                    out.append(line)
                else:
                    out.append(line.rstrip("\r\n") + " || true\n")
                    in_guard = False
                continue
            if not s.startswith("#") and (
                START_RE.match(line) or SYS_RE.match(line) or LDAP_RE.match(line)
            ):
                if "||" in line or "&&" in line:
                    out.append(line)
                elif s.endswith("\\"):
                    out.append(line)
                    in_guard = True
                else:
                    out.append(line.rstrip("\r\n") + " || true\n")
                continue
            out.append(line)
        with open(path, "w") as f:
            f.writelines(out)
        count += 1
    return count


if __name__ == "__main__":
    sdir = sys.argv[1] if len(sys.argv) > 1 else "/blfs_root/scripts"
    ver = sys.argv[2] if len(sys.argv) > 2 else ""
    n = sanitize_dir(sdir, ver)
    print(f"[seal-sanitize] Sanitized {n} BLFS build scripts in {sdir} (ver={ver or 'trunk'})")
