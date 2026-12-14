#!/usr/bin/env python3
"""Waits for Apple's notary verdicts through its web API, so it runs on Linux.

    notary-wait.py ID [ID...]

Needs APPLE_API_KEY (the .p8 contents), APPLE_API_KEY_ID and APPLE_API_ISSUER,
and `openssl` to sign the API token. Exits 1 when a submission is rejected
(after printing Apple's log) or still pending after NOTARY_WAIT_HOURS (6).
"""

import base64
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

API = os.environ.get("NOTARY_API", "https://appstoreconnect.apple.com/notary/v2")


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def der_to_raw(der: bytes) -> bytes:
    """An ECDSA signature from openssl (DER) as JWT wants it: r and s, 32 bytes each."""
    if der[0] != 0x30:
        raise ValueError("not a DER sequence")
    i = 2 if der[1] < 0x80 else 2 + (der[1] & 0x7F)
    out = b""
    for _ in range(2):
        if der[i] != 0x02:
            raise ValueError("not a DER integer")
        n = der[i + 1]
        out += der[i + 2 : i + 2 + n].lstrip(b"\x00").rjust(32, b"\x00")
        i += 2 + n
    return out


def token(key_path: str, key_id: str, issuer: str) -> str:
    now = int(time.time())
    head = b64url(json.dumps({"alg": "ES256", "kid": key_id, "typ": "JWT"}).encode())
    body = b64url(json.dumps({"iss": issuer, "iat": now, "exp": now + 1200, "aud": "appstoreconnect-v1"}).encode())
    signing_input = f"{head}.{body}".encode()
    der = subprocess.run(
        ["openssl", "dgst", "-sha256", "-sign", key_path],
        input=signing_input,
        capture_output=True,
        check=True,
    ).stdout
    return f"{head}.{body}.{b64url(der_to_raw(der))}"


def get(url: str, auth: str | None) -> dict:
    """GET with retries: runners drop connections during long waits."""
    for attempt in range(1, 6):
        req = urllib.request.Request(url, headers={"Authorization": f"Bearer {auth}"} if auth else {})
        try:
            with urllib.request.urlopen(req, timeout=60) as r:
                return json.load(r)
        except (urllib.error.URLError, TimeoutError, json.JSONDecodeError) as e:
            if isinstance(e, urllib.error.HTTPError) and e.code in (401, 403, 404):
                raise
            print(f"notary: {url}: {e}; retry {attempt} in {attempt * 20}s", file=sys.stderr)
            time.sleep(attempt * 20)
    raise RuntimeError(f"notary: {url} kept failing")


def wait(sub: str, auth) -> bool:
    deadline = time.time() + float(os.environ.get("NOTARY_WAIT_HOURS", "6")) * 3600
    last = None
    while True:
        status = get(f"{API}/submissions/{sub}", auth())["data"]["attributes"]["status"]
        if status != last:
            print(f"notary: {sub} {status}", flush=True)
            last = status
        if status == "Accepted":
            return True
        if status in ("Invalid", "Rejected"):
            logs = get(f"{API}/submissions/{sub}/logs", auth())["data"]["attributes"]
            url = logs.get("developerLogUrl")
            if url:
                print(json.dumps(get(url, None), indent=2))
            return False
        if time.time() > deadline:
            print(f"notary: gave up waiting on {sub}")
            return False
        time.sleep(float(os.environ.get("NOTARY_POLL_SECONDS", "30")))


def main() -> int:
    subs = sys.argv[1:]
    if not subs:
        print(__doc__, file=sys.stderr)
        return 2
    with tempfile.NamedTemporaryFile("w", suffix=".p8", delete=False) as f:
        f.write(os.environ["APPLE_API_KEY"])
        key = f.name
    try:
        key_id, issuer = os.environ["APPLE_API_KEY_ID"], os.environ["APPLE_API_ISSUER"]
        ok = all([wait(s, lambda: token(key, key_id, issuer)) for s in subs])
    finally:
        os.unlink(key)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
