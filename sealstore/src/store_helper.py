# seal-store network helper (run by seal-store with python3; standard library only).
#
#   flathub-search <query>          Flathub apps: app_id <TAB> name <TAB> summary
#   winget-search <query>           Windows catalog: id <TAB> name <TAB> version
#   winget-get <id> <out_dir>       download the newest x64 installer of a Windows app
#
# The Windows catalog is Microsoft's public winget index (the same one `winget` uses),
# cached in ~/.cache/seal-store for a week. Nothing here needs an account or a token.
import hashlib
import json
import os
import re
import sqlite3
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile

UA = {"User-Agent": "seal-store/0.2 (Seal Linux)"}
CACHE = os.path.join(os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache"), "seal-store")
WINGET_CDN = "https://cdn.winget.microsoft.com/cache"


def fetch(url, data=None, headers=None, timeout=30):
    h = dict(UA)
    if headers:
        h.update(headers)
    req = urllib.request.Request(url, data=data, headers=h)
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read()


def download(url, dest, timeout=600):
    """Streams url into dest (via dest.part); returns the SHA-256 of what was written."""
    sha = hashlib.sha256()
    req = urllib.request.Request(url, headers=UA)
    with urllib.request.urlopen(req, timeout=timeout) as r, open(dest + ".part", "wb") as f:
        while True:
            chunk = r.read(1 << 20)
            if not chunk:
                break
            sha.update(chunk)
            f.write(chunk)
    return sha.hexdigest()


def flathub_search(query):
    body = json.dumps({"query": query}).encode()
    raw = fetch("https://flathub.org/api/v2/search", data=body,
                headers={"Content-Type": "application/json"})
    hits = json.loads(raw).get("hits", [])
    for h in hits[:15]:
        app_id = h.get("app_id") or ""
        if not app_id:
            continue
        name = (h.get("name") or app_id).replace("\t", " ")
        summary = (h.get("summary") or "").replace("\t", " ").replace("\n", " ")
        print(f"{app_id}\t{name}\t{summary}")


def winget_db():
    os.makedirs(CACHE, exist_ok=True)
    db_path = os.path.join(CACHE, "winget-index.db")
    fresh = os.path.exists(db_path) and time.time() - os.path.getmtime(db_path) < 7 * 86400
    if not fresh:
        print("Downloading the Windows app catalog (about 22 MB, once a week)...", file=sys.stderr)
        msix = os.path.join(CACHE, "source.msix")
        with open(msix + ".part", "wb") as f:
            f.write(fetch(WINGET_CDN.replace("/cache", "/cache/source.msix"), timeout=180))
        os.replace(msix + ".part", msix)
        with zipfile.ZipFile(msix) as z:
            with z.open("Public/index.db") as src, open(db_path + ".part", "wb") as dst:
                dst.write(src.read())
        os.replace(db_path + ".part", db_path)
        os.remove(msix)
    return sqlite3.connect(db_path)


def version_key(v):
    return [int(p) if p.isdigit() else p for p in re.split(r"[.\-+]", v)]


def winget_rows(db, where, args):
    q = ("select i.id, n.name, v.version, m.pathpart from manifest m "
         "join ids i on m.id = i.rowid join names n on m.name = n.rowid "
         "join versions v on m.version = v.rowid where " + where)
    best = {}
    for pkg_id, name, ver, pathpart in db.execute(q, args):
        cur = best.get(pkg_id)
        try:
            newer = cur is None or version_key(ver) > version_key(cur[1])
        except TypeError:
            newer = cur is None or ver > cur[1]
        if newer:
            best[pkg_id] = (name, ver, pathpart)
    return best


def winget_search(query):
    db = winget_db()
    like = f"%{query}%"
    best = winget_rows(db, "i.id like ? or n.name like ?", (like, like))
    ql = query.lower()
    ranked = sorted(best.items(), key=lambda kv: (
        0 if kv[1][0].lower() == ql else 1 if kv[1][0].lower().startswith(ql) else 2, kv[0].lower()))
    for pkg_id, (name, ver, _) in ranked[:20]:
        print(f"{pkg_id}\t{name}\t{ver}")


def manifest_path(db, pathpart):
    parts = []
    row = pathpart
    while row is not None:
        r = db.execute("select parent, pathpart from pathparts where rowid = ?", (row,)).fetchone()
        if not r:
            break
        parts.append(r[1])
        row = r[0]
    return "/".join(reversed(parts))


def winget_get(pkg_id, out_dir):
    db = winget_db()
    best = winget_rows(db, "i.id = ? collate nocase", (pkg_id,))
    if not best:
        sys.exit(f"no Windows app with id '{pkg_id}' (search first: seal-store windows search <name>)")
    real_id, (name, ver, pathpart) = next(iter(best.items()))
    rel = manifest_path(db, pathpart)
    text = fetch(f"{WINGET_CDN}/{rel}").decode("utf-8", "replace")
    # Minimal YAML reading: each installer block lists Architecture, InstallerUrl and
    # InstallerSha256 (in any order); a new "- " list item starts the next block.
    installers = []
    cur = {}
    for line in text.splitlines():
        stripped = line.strip()
        s = stripped.lstrip("- ").strip()
        key, _, value = s.partition(":")
        value = value.strip().strip("'\"")
        if stripped.startswith("- ") and cur.get("url"):
            installers.append(cur)
            cur = {"arch": cur.get("arch")}  # an Architecture set above applies to later items
        if key == "Architecture":
            cur["arch"] = value
        elif key == "InstallerUrl":
            cur["url"] = value
        elif key == "InstallerSha256":
            cur["sha256"] = value.lower()
    if cur.get("url"):
        installers.append(cur)
    if not installers:
        sys.exit(f"{name} {ver}: the catalog lists no direct download")
    pick = next((i for i in installers if i.get("arch") == "x64"), None) or \
        next((i for i in installers if i.get("arch") in (None, "neutral")), None) or installers[0]
    url = pick["url"]
    os.makedirs(out_dir, exist_ok=True)
    fname = os.path.basename(urllib.parse.urlparse(url).path)
    if fname in ("", ".", ".."):
        fname = f"{real_id}-{ver}.exe"
    dest = os.path.join(out_dir, fname)
    print(f"Downloading {name} {ver} from {urllib.parse.urlparse(url).netloc} ...", file=sys.stderr)
    got = download(url, dest)
    want = pick.get("sha256")
    if want and got != want:
        os.remove(dest + ".part")
        sys.exit(f"{name}: the download does not match the catalog's checksum (damaged or changed); "
                 "nothing was saved. Try again later.")
    if not want:
        print("(the catalog lists no checksum for this download, so it could not be verified)",
              file=sys.stderr)
    os.replace(dest + ".part", dest)
    print(dest)


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    try:
        if cmd == "flathub-search":
            flathub_search(" ".join(sys.argv[2:]))
        elif cmd == "winget-search":
            winget_search(" ".join(sys.argv[2:]))
        elif cmd == "winget-get":
            winget_get(sys.argv[2], sys.argv[3])
        else:
            sys.exit("usage: store_helper.py flathub-search|winget-search|winget-get ...")
    except urllib.error.URLError as e:
        sys.exit(f"network error: {e.reason if hasattr(e, 'reason') else e} (check the internet connection)")


if __name__ == "__main__":
    main()
