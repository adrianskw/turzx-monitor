#!/usr/bin/python3
"""Claude's saved resets (count and expiry), read with the browser's claude.ai login.

Claude Code's status line carries Claude's limits but not its saved resets, and Anthropic's API
shows them only to a known app, so this asks claude.ai the way its usage page does: with the
signed-in browser's cookies. It reads Chrome's (or Chromium's/Brave's) cookie store, decrypts
the claude.ai cookies with the key the browser keeps in the desktop keyring (`secret-tool`;
the AES decryption runs in this script, so the key never appears in a process list), and sends
them to claude.ai with `curl` (fed on stdin, so no cookie shows in a process list either).

Prints one line of JSON: {"observed_at": t, "grants": [{"count": n, "expires_at": t|null}]}.
Only counts and timestamps leave this script; cookies, the key and the organization stay in it.
On failure it prints the error's kind (never its text) to stderr and exits 1.

Standard library only; run by the turzx usage pane every five minutes.
"""

import hashlib
import json
import math
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
from datetime import datetime
from pathlib import Path

DOMAIN = "claude.ai"
# (cookie store, keyring "application" attribute, User-Agent product), most likely first
BROWSERS = [
    ("google-chrome", "chrome", "Chrome"),
    ("chromium", "chromium", "Chrome"),
    ("BraveSoftware/Brave-Browser", "brave", "Chrome"),
]
NEEDED = ("sessionKey", "lastActiveOrg")


class Unavailable(Exception):
    """No usable login (signed out, locked keyring, unknown store)."""


def timestamp(value):
    if value is None:
        return None
    if isinstance(value, str):
        return datetime.fromisoformat(value.replace("Z", "+00:00")).timestamp()
    if type(value) in (int, float) and math.isfinite(value) and value > 0:
        return float(value)
    raise ValueError("invalid expiry")


def claude_grants(data, now):
    """Usable saved resets from claude.ai's usage answer, one entry per grant."""
    block = data.get("cedar_ember")
    if not isinstance(block, dict):
        raise ValueError("reset inventory unavailable")
    if block.get("eligible") is False:
        return []
    grants = []
    for grant in block.get("grants") or []:
        count = grant["resets_left"]
        if type(count) is not int or not 0 <= count <= 1000:
            raise ValueError("invalid reset count")
        start, end = timestamp(grant.get("starts_at")), timestamp(grant.get("ends_at"))
        if (count and not grant.get("paused", False) and (start is None or start <= now)
                and (end is None or end > now)):
            grants.append({"count": count, "expires_at": end})
    return grants


def run(args, stdin=None, timeout=10):
    return subprocess.run(args, input=stdin, capture_output=True, timeout=timeout, check=False)


def keyring_password(application):
    try:
        out = run(["secret-tool", "lookup", "application", application])
    except (OSError, subprocess.SubprocessError):
        return None
    return out.stdout.strip() if out.returncode == 0 and out.stdout.strip() else None


def _xtime(a):
    return ((a << 1) ^ 0x1B) & 0xFF if a & 0x80 else a << 1


def _mul(a, b):
    out = 0
    while b:
        if b & 1:
            out ^= a
        a, b = _xtime(a), b >> 1
    return out


def _tables():
    """AES's S-box and inverse S-box, built from GF(2^8) inverses (FIPS-197 5.1.1)."""
    exp, log, x = [0] * 255, [0] * 256, 1
    for i in range(255):
        exp[i], log[x] = x, i
        x ^= _xtime(x)  # times 3, a generator of the field
    sbox = [0x63] * 256
    for a in range(1, 256):
        b = exp[(255 - log[a]) % 255]
        rot = [((b << n) | (b >> (8 - n))) & 0xFF for n in range(1, 5)]
        sbox[a] = b ^ rot[0] ^ rot[1] ^ rot[2] ^ rot[3] ^ 0x63
    inverse = [0] * 256
    for a, b in enumerate(sbox):
        inverse[b] = a
    return sbox, inverse


SBOX, INV_SBOX = _tables()
MUL9, MUL11, MUL13, MUL14 = ([_mul(a, k) for a in range(256)] for k in (9, 11, 13, 14))


def _round_keys(key):
    """The 11 round keys of AES-128, each 16 bytes in column order."""
    words, rcon = [list(key[i:i + 4]) for i in range(0, 16, 4)], 1
    for i in range(4, 44):
        t = list(words[i - 1])
        if i % 4 == 0:
            t = [SBOX[b] for b in t[1:] + t[:1]]
            t[0] ^= rcon
            rcon = _xtime(rcon)
        words.append([a ^ b for a, b in zip(words[i - 4], t)])
    return [sum(words[4 * r:4 * r + 4], []) for r in range(11)]


def _decrypt_block(block, keys):
    """One AES-128 block through the inverse cipher; byte i is row i % 4, column i // 4."""
    s = [a ^ b for a, b in zip(block, keys[10])]
    for rnd in range(9, -1, -1):
        s = [INV_SBOX[s[r + 4 * ((i // 4 - r) % 4)]] for i in range(16) for r in [i % 4]]
        s = [a ^ b for a, b in zip(s, keys[rnd])]
        if rnd:
            mixed = []
            for c in range(0, 16, 4):
                a0, a1, a2, a3 = s[c:c + 4]
                mixed += [MUL14[a0] ^ MUL11[a1] ^ MUL13[a2] ^ MUL9[a3],
                          MUL9[a0] ^ MUL14[a1] ^ MUL11[a2] ^ MUL13[a3],
                          MUL13[a0] ^ MUL9[a1] ^ MUL14[a2] ^ MUL11[a3],
                          MUL11[a0] ^ MUL13[a1] ^ MUL9[a2] ^ MUL14[a3]]
            s = mixed
    return bytes(s)


def aes128_cbc_decrypt(key, iv, body):
    """AES-128-CBC with PKCS#7 padding, or None if the body or its padding is malformed.

    In-process on purpose: handing the key to `openssl -K` would show it in the process list.
    """
    if len(key) != 16 or len(iv) != 16 or not body or len(body) % 16:
        return None
    keys, previous, plain = _round_keys(key), iv, bytearray()
    for i in range(0, len(body), 16):
        block = body[i:i + 16]
        plain += bytes(a ^ b for a, b in zip(_decrypt_block(block, keys), previous))
        previous = block
    pad = plain[-1]
    if not 1 <= pad <= 16 or plain[-pad:] != bytes([pad]) * pad:
        return None
    return bytes(plain[:-pad])


def decrypt(blob, keys, host, db_version):
    """A Linux Chromium cookie: "v10"/"v11" + AES-128-CBC (IV of spaces, PKCS#7)."""
    prefix, body = bytes(blob[:3]), bytes(blob[3:])
    key = keys.get(prefix)
    if key is None or not body:
        return None
    plain = aes128_cbc_decrypt(key, b" " * 16, body)
    if plain is None:
        return None
    if db_version >= 24:  # newer stores prefix the value with SHA-256 of the host
        if plain[:32] != hashlib.sha256(host.encode()).digest():
            return None
        plain = plain[32:]
    try:
        return plain.decode()
    except UnicodeDecodeError:
        return None


def browser_cookies():
    """claude.ai cookies from the first browser store holding a login, newest profile first."""
    config = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    stores = []
    for folder, app, product in BROWSERS:
        for path in (config / folder).glob("*/Cookies"):
            try:
                mtime = path.stat().st_mtime
            except OSError:
                continue
            stores.append((mtime, path, app, product))
    for _, path, app, product in sorted(stores, reverse=True):
        with tempfile.TemporaryDirectory() as tmp:  # the browser keeps the store locked
            copy = Path(tmp) / "Cookies"
            try:
                shutil.copyfile(path, copy)
                for suffix in ("-wal", "-shm"):
                    sibling = Path(str(path) + suffix)
                    if sibling.exists():
                        shutil.copyfile(sibling, Path(str(copy) + suffix))
                db = sqlite3.connect(copy)
                try:
                    version = db.execute("select value from meta where key='version'").fetchone()
                    version = int(version[0]) if version else 0
                    rows = db.execute(
                        "select host_key, name, value, encrypted_value from cookies"
                        " where host_key = ? or host_key = ?", (DOMAIN, "." + DOMAIN)).fetchall()
                finally:
                    db.close()
            except (OSError, sqlite3.Error, ValueError):
                continue
        if not {name for _, name, _, _ in rows} >= set(NEEDED):
            continue
        keys = {b"v10": hashlib.pbkdf2_hmac("sha1", b"peanuts", b"saltysalt", 1, 16)}
        password = keyring_password(app)
        if password:
            keys[b"v11"] = hashlib.pbkdf2_hmac("sha1", password, b"saltysalt", 1, 16)
        jar = {}
        for host, name, value, encrypted in rows:
            if not value and encrypted:
                value = decrypt(encrypted, keys, host, version)
            if value:
                jar[name] = value
        if all(jar.get(name) for name in NEEDED):
            return jar, product
    raise Unavailable("no signed-in browser")


def browser_version(product):
    for cmd in ("google-chrome-stable", "chromium", "brave"):
        if shutil.which(cmd):
            try:
                out = run([cmd, "--version"])
            except (OSError, subprocess.SubprocessError):
                continue
            for word in out.stdout.decode(errors="replace").split():
                if word[:1].isdigit():
                    return word.split(".")[0]
    return "142"


def _escape_curl_header(value):
    if any(ch in value for ch in ("\r", "\n", "\x00")):
        raise ValueError("invalid header value")
    return value.replace("\\", "\\\\").replace('"', '\\"')


def get(url, jar, product):
    """GET a claude.ai JSON path as the browser would; cookies go to curl on stdin."""
    agent = (f"Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) "
             f"{product}/{browser_version(product)}.0.0.0 Safari/537.36")
    cookie = "; ".join(f"{k}={v}" for k, v in jar.items())
    config = "\n".join(f'header = "{_escape_curl_header(h)}"' for h in (
        f"Cookie: {cookie}", f"User-Agent: {agent}", "Accept: application/json",
        f"Referer: https://{DOMAIN}/settings/usage", f"Origin: https://{DOMAIN}",
        "anthropic-client-platform: web_claude_ai"))
    out = run(["curl", "-sS", "--compressed", "--max-time", "8", "-w", "\n%{http_code}",
               "-K", "-", url], stdin=config.encode())
    body, _, status = out.stdout.decode(errors="replace").rpartition("\n")
    if out.returncode != 0:
        raise ConnectionError("network")
    if status != "200":
        raise PermissionError(f"HTTP {status}")
    return json.loads(body)


def fetch():
    jar, product = browser_cookies()
    org = jar["lastActiveOrg"]
    if not org or not all((c.isascii() and c.isalnum()) or c == "-" for c in org):
        raise ValueError("invalid organization")
    data = get(f"https://{DOMAIN}/api/organizations/{org}/usage?cedar_ember=1", jar, product)
    return {"observed_at": time.time(), "grants": claude_grants(data, time.time())}


if __name__ == "__main__":
    try:
        print(json.dumps(fetch()))
    except Exception as error:
        # Exception text can include authenticated URLs or server data: print only the kind,
        # and an HTTP status, which carries nothing private.
        detail = str(error) if isinstance(error, PermissionError) else ""
        print(type(error).__name__, detail, file=sys.stderr)
        sys.exit(1)
