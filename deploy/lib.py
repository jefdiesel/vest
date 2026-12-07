#!/usr/bin/env python3
"""Helpers for deploy/deploy.sh (standard library only; no keys ever pass through here).

  lib.py params FILE                         params.toml as JSON (refuses key-like fields)
  lib.py network-check RPC CHANNEL ZONE VER  the chain's channel, zone and LEZ version vs the pins
  lib.py header-image RPC PROGRAM            image id a program header holds (exit 1: none)
  lib.py config-token RPC PROGRAM            canonical token program pinned in (C, V) (exit 1: uninit)
  lib.py check-images EXPECTED VEST_ELF VEST_ID [TOKEN_ELF TOKEN_ID]   the image gate
  lib.py write-profile OUT NAME RPC VER CHANNEL ZONE VESTING TOKEN     a networks/*.json profile
  lib.py self-test
"""
from __future__ import annotations

import hashlib
import json
import sys
try:
    import tomllib
except ImportError:  # Python < 3.11
    sys.exit("deploy/lib.py needs Python 3.11 or newer (tomllib); set PY=")
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
VERSIONS_FILE = HERE.parent / "networks" / "lez-versions.json"
B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
LOADER = bytes([0xFE] * 32)
PDA_PREFIX = b"/LEE/v0.2/AccountId/PDA/".ljust(32, b"\0")
CONFIG_SEED_TAG = b"/RFP017/vesting/config/v1"
CONFIG_STATE_TAG = 0xC0
CONFIG_VERSION = 1
FORBIDDEN = ("key", "secret", "password", "mnemonic", "phrase", "seed")


def b58encode(data: bytes) -> str:
    n = int.from_bytes(data, "big")
    out = ""
    while n:
        n, r = divmod(n, 58)
        out = B58[r] + out
    return "1" * (len(data) - len(data.lstrip(b"\0"))) + out


def b58decode(text: str) -> bytes:
    n = 0
    for c in text:
        n = n * 58 + B58.index(c)
    raw = n.to_bytes((n.bit_length() + 7) // 8, "big") if n else b""
    return b"\0" * (len(text) - len(text.lstrip("1"))) + raw


def account(text: str) -> bytes:
    text = text.strip()
    if "/" in text:
        text = text.split("/", 1)[1]
    if len(text) == 64 and all(c in "0123456789abcdefABCDEF" for c in text):
        raw = bytes.fromhex(text)
    else:
        raw = b58decode(text)
    if len(raw) != 32:
        raise ValueError(f"not a 32-byte account id: {text}")
    return raw


def rpc_try(rpc: str, method: str, params=None):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": [] if params is None else params}).encode()
    req = urllib.request.Request(rpc, data=body, headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            answer = json.loads(resp.read().decode())
    except urllib.error.HTTPError as exc:
        answer = json.loads(exc.read().decode())
    return answer.get("result"), answer.get("error")


def rpc(rpc_url: str, method: str, params=None):
    result, error = rpc_try(rpc_url, method, params)
    if error:
        raise RuntimeError(f"{method}: {error}")
    return result


def actor_state(rpc_url: str, acct: bytes, program: bytes) -> bytes:
    res = rpc(rpc_url, "getAccountView", [{"account_id": b58encode(acct), "program_account_id": b58encode(program)}])
    if not res:
        return b""
    data = res.get("data") or {}
    states = data.get("actor_states") or data.get("shards") or {}
    arr = states.get(b58encode(program))
    if not arr:
        return b""
    if isinstance(arr, str):
        import base64
        return base64.b64decode(arr)
    return bytes(arr)


def scan_forbidden(obj, path=""):
    found = []
    if isinstance(obj, dict):
        for k, v in obj.items():
            p = f"{path}.{k}" if path else k
            if any(word in k.lower() for word in FORBIDDEN) and not k.lower().endswith(("_file", "_id", "image_ids")):
                found.append(p)
            found += scan_forbidden(v, p)
    return found


def cmd_params(args):
    params = tomllib.loads(Path(args[0]).read_text())
    bad = scan_forbidden(params)
    if bad:
        print(json.dumps({"ok": False, "errors": [f"key-like field in params: {b}" for b in bad]}))
        return 1
    print(json.dumps({"ok": True, **params}))
    return 0


def network_check(rpc_url, expected_channel, expected_zone, lez_version):
    table = json.loads(VERSIONS_FILE.read_text())["versions"]
    errors = []
    channel, _ = rpc_try(rpc_url, "getChannelId")
    channel = str(channel or "").lower()
    if expected_channel and channel != expected_channel.lower():
        errors.append(f"channel {channel}, expected {expected_channel}")
    zone, zerr = rpc_try(rpc_url, "getZoneId")
    zone = str(zone or "").lower() or None
    version = lez_version or None
    if version and version not in table:
        errors.append(f"LEZ {version} is not in networks/lez-versions.json")
    if not version:
        signs = sorted((v for v, e in table.items() if e.get("signs_zone")), key=lambda v: [int(x) for x in v.split(".")])
        version = signs[-1] if zone and signs else None
        if not version:
            errors.append(f"can't tell the LEZ version of {rpc_url} ({zerr}); set [network].lez_version")
    if expected_zone and zone != expected_zone.lower():
        errors.append(f"zone {zone}, expected {expected_zone}")
    return {"ok": not errors, "channel_id": channel, "zone_id": zone or "", "lez_version": version or "", "errors": errors}


def cmd_network_check(args):
    rpc_url, channel, zone, version = (args + ["", "", "", ""])[:4]
    out = network_check(rpc_url, channel.strip(), zone.strip(), version.strip())
    print(json.dumps(out))
    return 0 if out["ok"] else 1


def header_image(rpc_url, program_text):
    st = actor_state(rpc_url, account(program_text), LOADER)
    # LoaderEntry::Header: tag 0, image id (32), first segment (32), immutable (1).
    if len(st) == 66 and st[0] == 0:
        return st[1:33].hex()
    return None


def cmd_header_image(args):
    image = header_image(args[0], args[1])
    if image:
        print(image)
        return 0
    return 1


def config_address(program_bytes: bytes) -> bytes:
    seed = hashlib.sha256(CONFIG_SEED_TAG).digest()
    return hashlib.sha256(PDA_PREFIX + program_bytes + seed).digest()


def decode_config_state(raw: bytes) -> bytes | None:
    if not raw:
        return None
    if len(raw) != 34 or raw[0] != CONFIG_STATE_TAG or raw[1] != CONFIG_VERSION:
        raise ValueError(f"unexpected config state ({len(raw)} bytes)")
    return raw[2:34]


def config_token_program(rpc_url: str, program_text: str) -> str | None:
    prog = account(program_text)
    st = actor_state(rpc_url, config_address(prog), prog)
    tp = decode_config_state(st)
    return b58encode(tp) if tp else None


def cmd_config_token(args):
    tp = config_token_program(args[0], args[1])
    if tp:
        print(tp)
        return 0
    return 1


def load_expected(path):
    out = {}
    for line in Path(path).read_text().splitlines():
        line = line.split("#", 1)[0].strip()
        if "=" in line:
            k, v = (x.strip() for x in line.split("=", 1))
            out[k] = v.lower()
    return out


def check_images(expected_path, pairs):
    exp = load_expected(expected_path)
    errors = []
    for label, elf, image in pairs:
        want_id, want_sha = exp.get(f"{label}_image_id"), exp.get(f"{label}_elf_sha256")
        if not want_id:
            errors.append(f"{expected_path} pins no {label}_image_id")
            continue
        if image.lower() != want_id:
            errors.append(f"{label}: ELF image {image}, pinned {want_id}")
        if want_sha:
            sha = hashlib.sha256(Path(elf).read_bytes()).hexdigest()
            if sha != want_sha:
                errors.append(f"{label}: ELF sha256 {sha}, pinned {want_sha}")
    return {"ok": not errors, "errors": errors}


def cmd_check_images(args):
    pairs = [("vesting", args[1], args[2])]
    if len(args) >= 5 and args[3]:
        pairs.append(("token", args[3], args[4]))
    out = check_images(args[0], pairs)
    print(json.dumps(out))
    return 0 if out["ok"] else 1


def cmd_write_profile(args):
    out, name, rpc_url, version, channel, zone, vesting, token = (args + [""] * 8)[:8]
    profile = {
        "name": name,
        "lez_version": version,
        "rpc": rpc_url,
        "channel_id": channel,
        "zone_id": zone,
        "programs": {"vesting": vesting, "token": token},
    }
    Path(out).write_text(json.dumps(profile, indent=2) + "\n")
    print(out)
    return 0


def cmd_self_test():
    sample = bytes(range(32))
    assert b58decode(b58encode(sample)) == sample
    assert account("Public/" + b58encode(sample)) == sample
    assert account(sample.hex()) == sample
    assert scan_forbidden({"accounts": {"payer": "x"}, "keys": {"secret": "y"}}) == ["keys", "keys.secret"]
    assert scan_forbidden({"artifacts": {"expected_image_ids_file": "x"}}) == []
    c1 = config_address(sample)
    assert len(c1) == 32 and c1 == config_address(sample) and c1 != sample
    assert c1 != config_address(bytes([7] * 32))
    assert decode_config_state(b"") is None
    assert decode_config_state(bytes([CONFIG_STATE_TAG, CONFIG_VERSION]) + sample) == sample
    try:
        decode_config_state(bytes([1, CONFIG_VERSION]) + sample)
        raise AssertionError("bad config tag must raise")
    except ValueError:
        pass
    import tempfile
    with tempfile.TemporaryDirectory() as d:
        elf = Path(d, "g.bin"); elf.write_bytes(b"elf")
        sha = hashlib.sha256(b"elf").hexdigest()
        exp = Path(d, "e.txt"); exp.write_text(f"# c\nvesting_image_id = {'ab' * 32}\nvesting_elf_sha256 = {sha}\n")
        assert check_images(exp, [("vesting", elf, "ab" * 32)])["ok"]
        assert not check_images(exp, [("vesting", elf, "cd" * 32)])["ok"]
        assert not check_images(exp, [("token", elf, "ab" * 32)])["ok"]
    print("self-test ok")
    return 0


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    cmd, args = sys.argv[1], sys.argv[2:]
    table = {
        "params": cmd_params, "network-check": cmd_network_check, "header-image": cmd_header_image,
        "config-token": cmd_config_token, "check-images": cmd_check_images, "write-profile": cmd_write_profile,
    }
    if cmd == "self-test":
        return cmd_self_test()
    if cmd not in table:
        print(__doc__)
        return 2
    return table[cmd](args)


if __name__ == "__main__":
    sys.exit(main())
