"""Read-only saved-reset inventory, using the usage CLIs' existing browser login.

Run this file with the system Python, where waybar-ai-usage is installed. Only
counts and expiry timestamps leave the helper; credentials and grant IDs do not.
"""
import json
import math
import sys
import time
from datetime import datetime


def timestamp(value):
    if value is None:
        return None
    if isinstance(value, str):
        return datetime.fromisoformat(value.replace("Z", "+00:00")).timestamp()
    if type(value) in (int, float) and math.isfinite(value) and value > 0:
        return float(value)
    raise ValueError("invalid expiry")


def claude_grants(data, now):
    block = data.get("cedar_ember")
    if not isinstance(block, dict):
        raise ValueError("reset inventory unavailable")
    if block.get("eligible") is False:
        return []
    grants = []
    for grant in block["grants"]:
        count = grant["resets_left"]
        if type(count) is not int or not 0 <= count <= 1000:
            raise ValueError("invalid reset count")
        start, end = timestamp(grant.get("starts_at")), timestamp(grant.get("ends_at"))
        if count and not grant.get("paused", False) and (start is None or start <= now) and (end is None or end > now):
            grants.append({"count": count, "expires_at": end})
    return grants


def codex_grants(data, now):
    count = data["available_count"]
    if type(count) is not int or not 0 <= count <= 1000:
        raise ValueError("invalid reset count")
    grants = []
    available = [g for g in data.get("credits", []) if g.get("status") == "available"]
    if len(available) > count:
        raise ValueError("inconsistent reset inventory")
    for grant in available:
        end = timestamp(grant.get("expires_at"))
        if end is None or end > now:
            grants.append({"count": 1, "expires_at": end})
    if count > len(available):
        grants.append({"count": count - len(available), "expires_at": None})
    return grants


def inventory_status(data, now):
    """Return live count/nearest expiry; expired grants disappear between polls."""
    try:
        age = now - data["observed_at"]
        if not math.isfinite(age) or not -5 <= age <= 600:
            return None
        total, expiry = 0, None
        for grant in data["grants"]:
            count, end = grant["count"], grant["expires_at"]
            if type(count) is not int or not 0 <= count <= 1000:
                return None
            if end is not None and (type(end) not in (int, float) or not math.isfinite(end)):
                return None
            if end is None or end > now:
                total += count
                if count and end is not None:
                    expiry = end if expiry is None else min(expiry, end)
        return (total, expiry) if total <= 1000 else None
    except (KeyError, TypeError, ValueError):
        return None


def fetch(provider):
    from common import load_cookies
    from curl_cffi import requests
    domain = "claude.ai" if provider == "claude" else "chatgpt.com"
    cookies, browser = load_cookies(domain)
    headers = {"Referer": f"https://{domain}/", "Origin": f"https://{domain}", "Accept": "application/json"}
    impersonate = "firefox" if browser == "firefox" else "chrome"

    def get(url):
        response = requests.get(url, cookies=cookies, headers=headers,
                                impersonate=impersonate, timeout=8)
        response.raise_for_status()
        return response.json()

    if provider == "claude":
        org = cookies.get("lastActiveOrg")
        if not org:
            raise ValueError("missing organization")
        data = get(f"https://claude.ai/api/organizations/{org}/usage?cedar_ember=1")
        grants = claude_grants(data, time.time())
    elif provider == "codex":
        session = get("https://chatgpt.com/api/auth/session")
        headers["Authorization"] = f"Bearer {session['accessToken']}"
        headers["oai-product-sku"] = "CODEX"
        headers["originator"] = "Codex Desktop"
        data = get("https://chatgpt.com/backend-api/wham/rate-limit-reset-credits")
        grants = codex_grants(data, time.time())
    else:
        raise ValueError("unknown provider")
    return {"grants": grants, "observed_at": time.time()}


if __name__ == "__main__":
    try:
        print(json.dumps(fetch(sys.argv[1])))
    except Exception as error:
        # Exception text can include authenticated URLs or server response data.
        print(type(error).__name__, file=sys.stderr)
        sys.exit(1)
