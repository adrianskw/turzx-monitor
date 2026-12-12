#!/usr/bin/env python3
"""Prepare a private HTTPS endpoint and print its Android pairing code."""

import argparse
import base64
import ipaddress
import os
from pathlib import Path
import secrets
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("address", help="desktop IPv4 address: Tailscale (tailscale ip -4) or Wi-Fi")
    parser.add_argument("--port", type=int, default=8640)
    parser.add_argument(
        "--directory", type=Path,
        default=Path(__file__).resolve().parents[1] / ".turzx-phone",
    )
    args = parser.parse_args()
    try:
        address = ipaddress.IPv4Address(args.address)
    except ValueError:
        parser.error("use a specific IPv4 address and valid port")
    if address.is_unspecified or address.is_multicast or not 0 < args.port <= 65535:
        parser.error("use a specific IPv4 address and valid port")

    os.umask(0o077)
    directory = args.directory
    directory.mkdir(parents=True, exist_ok=True, mode=0o700)
    if directory.stat().st_mode & 0o077:
        parser.error("the pairing directory must be accessible only to its owner")

    listen = f"{address}:{args.port}"
    required = ("certificate.der", "private.der", "token", "listen")
    marker = directory / "listen"
    existing_ok = (
        all((directory / name).is_file() for name in required)
        and marker.read_text().strip() == listen
    )
    if not existing_ok:
        with tempfile.TemporaryDirectory(dir=directory) as workdir:
            work = Path(workdir)
            key = work / "key.pem"
            cert = work / "certificate.der"
            private = work / "private.der"
            token = work / "token"
            config = work / "listen"
            subprocess.run([
                "openssl", "req", "-new", "-x509", "-newkey", "ec",
                "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "730",
                "-subj", "/CN=Turzx Companion", "-addext", f"subjectAltName=IP:{address}",
                "-keyout", key, "-outform", "DER", "-out", cert,
            ], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            subprocess.run([
                "openssl", "pkcs8", "-topk8", "-nocrypt", "-in", key,
                "-outform", "DER", "-out", private,
            ], check=True)
            token.write_text(secrets.token_hex(32) + "\n")
            config.write_text(listen + "\n")
            for path in (cert, private, token, config):
                os.chmod(path, 0o600)
                path.replace(directory / path.name)
    for name in required:
        if (directory / name).stat().st_mode & 0o077:
            os.chmod(directory / name, 0o600)

    token = (directory / "token").read_text().strip()
    cert = base64.urlsafe_b64encode((directory / "certificate.der").read_bytes()).decode()
    print(f"https://{listen}#{token}.{cert}")


if __name__ == "__main__":
    main()
