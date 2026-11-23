#!/usr/bin/env python3
"""Sanitize jhalfs-generated BLFS scripts for unattended chroot builds.

Fixes applied to every generated /blfs_root/scripts/* file:
  1. Rewrites dead /patches/blfs/svn/ -> /patches/blfs/<ver>/ and
     /blfs/downloads/systemd/ -> /blfs/downloads/<ver>-systemd/.
  2. Injects a `wget()` wrapper that automatically falls back to official BLFS
     release mirrors (ftp.osuosl.org / ftp2.osuosl.org / lfs-matrix.net) and
     curl with browser User-Agent whenever upstream returns 429/403/404/timeout.
  3. Comments out **EDITME...** placeholder commands (handled in Stage 04).
  4. Guards chroot-impossible runtime commands (`systemctl start/restart/...`,
     `ldapsearch`) and makes `groupadd`/`useradd`/`usermod` idempotent across
     resumed runs (including backslash-continued multiline commands).
"""

import glob
import os
import re
import sys

START_RE = re.compile(r"^\s*(?:/usr/sbin/|/sbin/)?(?:groupadd|useradd|usermod)\b")
SYS_RE = re.compile(
    r"^\s*(?:/usr/bin/|/bin/)?systemctl\s+(?:start|restart|reload|stop|daemon-reload)\b"
)
LDAP_RE = re.compile(r"^\s*ldapsearch\b")

WGET_FALLBACK_SNIPPET = r'''# [seal-mirror-fallback] Retry failed/429/404/HTML-interstitial wget downloads against official BLFS mirrors
_seal_is_html_bogus() {
    case "$1" in
        *.html|*.htm) return 1 ;;
    esac
    [ -f "$1" ] || return 0
    if head -c 512 "$1" 2>/dev/null | grep -qiE '<!doctype html|<html'; then
        return 0
    fi
    return 1
}
wget() {
    local _url="" _arg _file _first _ver="${SEAL_BLFS_VER:-13.1}" _m
    for _arg in "$@"; do
        case "$_arg" in
            http://*|https://*|ftp://*) _url="$_arg" ;;
        esac
    done
    _file="${_url##*/}"
    _file="${_file%%\?*}"
    if command wget "$@"; then
        if [ -z "$_file" ] || ! _seal_is_html_bogus "$_file"; then
            return 0
        fi
        echo "[seal-mirror-fallback] $_file looks like an HTML page, discarding & trying official BLFS ${_ver} mirrors..." >&2
        rm -f "$_file"
    fi
    [ -n "$_url" ] || return 1
    _first="$(printf '%s' "$_file" | cut -c1 | tr 'A-Z' 'a-z')"
    echo "[seal-mirror-fallback] primary wget failed for $_file; trying official BLFS ${_ver} mirrors..." >&2
    for _m in \
        "https://ftp.osuosl.org/pub/blfs/${_ver}/${_first}/${_file}" \
        "https://ftp2.osuosl.org/pub/blfs/${_ver}/${_first}/${_file}" \
        "https://ftp.osuosl.org/pub/blfs/conglomeration/${JH_PKG_DIR:-}/${_file}" \
        "https://ftp.lfs-matrix.net/pub/blfs/${_ver}/${_first}/${_file}" \
        "https://www.linuxfromscratch.org/patches/blfs/${_ver}/${_file}" \
        "https://www.linuxfromscratch.org/blfs/downloads/${_ver}-systemd/${_file}"; do
        if command wget -T 30 -t 2 -O "$_file" "$_m" && ! _seal_is_html_bogus "$_file"; then
            return 0
        fi
        rm -f "$_file"
    done
    if command -v curl >/dev/null 2>&1; then
        if curl -fL --retry 3 -A "Mozilla/5.0" -o "$_file" "$_url" && ! _seal_is_html_bogus "$_file"; then
            return 0
        fi
        rm -f "$_file"
    fi
    return 1
}
'''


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
        injected = "# [seal-mirror-fallback]" in raw
        for line in lines:
            s = line.strip()
            if not injected and s == "set -e":
                out.append(line)
                out.append(f'export SEAL_BLFS_VER="{blfs_ver or "13.1"}"\n')
                out.append(WGET_FALLBACK_SNIPPET)
                injected = True
                continue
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
    print(f"[seal-sanitize] Sanitized {n} BLFS build scripts in {sdir} (ver={ver or '13.1'})")
