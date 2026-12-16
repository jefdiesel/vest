#!/usr/bin/env python3
"""Read Vest program events back from a LEZ v0.4.1 indexer_service with getEvents.

Usage: query-vest-events.py [indexer_url] [tx_list.tsv ...] [--program PROGRAM_ID] [--profile NAME_OR_PATH]
Writes the requests, raw results and decoded events to stdout (the run script tees it into
getevents-vest.log). Read-only: only getStatus / getLastFinalizedBlockId / getEvents calls.
"""
import argparse, base64, datetime, hashlib, json, os, struct, sys, urllib.request

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
REPO_ROOT = os.path.abspath(os.path.join(SCRIPT_DIR, "..", ".."))
NETWORKS_DIR = os.path.join(REPO_ROOT, "networks")
DEFAULT_TX_LISTS = [
    os.path.join(SCRIPT_DIR, "txs-ag79c-20261213.tsv"),
    os.path.join(SCRIPT_DIR, "txs-ag79c-20261214.tsv"),
]


def default_program_id(profile=None):
    """Load the current Vest program id from networks/ (default network in networks/index.json)."""
    if profile and os.path.isfile(profile):
        path = profile
    else:
        name = profile
        if not name:
            index_path = os.path.join(NETWORKS_DIR, "index.json")
            with open(index_path, "r", encoding="utf-8") as f:
                name = json.load(f)["default"]
        path = os.path.join(NETWORKS_DIR, f"{name}.json")
    with open(path, "r", encoding="utf-8") as f:
        data = json.load(f)
    vesting = data["programs"]["vesting"]
    return vesting["id"] if isinstance(vesting, dict) else vesting


def parse_args(argv=None):
    parser = argparse.ArgumentParser(
        description="Read Vest program events back from a LEZ v0.4.1 indexer_service with getEvents."
    )
    parser.add_argument(
        "indexer_url",
        nargs="?",
        default="http://127.0.0.1:8779",
        help="Indexer JSON-RPC URL (default: http://127.0.0.1:8779)",
    )
    parser.add_argument(
        "tx_lists",
        nargs="*",
        default=None,
        help="TSV list(s) of transactions to point-query (default: txs-ag79c-20261213.tsv and txs-ag79c-20261214.tsv)",
    )
    parser.add_argument(
        "--program",
        dest="program",
        default=None,
        help="Vest program id (base58). Defaults to programs.vesting.id from networks/.",
    )
    parser.add_argument(
        "--profile",
        dest="profile",
        default=None,
        help="Network profile name in networks/ or path to JSON profile (default: networks/index.json default).",
    )
    args = parser.parse_args(argv)
    if not args.tx_lists:
        args.tx_lists = list(DEFAULT_TX_LISTS)
    if not args.program:
        args.program = default_program_id(args.profile)
    return args


URL = "http://127.0.0.1:8779"
TXS = list(DEFAULT_TX_LISTS)
VEST = default_program_id()
VARIANTS = [
    "Created",
    "Claimed",
    "Cancelled",
    "MilestoneSignalled",
    "BeneficiaryTransferred",
    "MadeIrrevocable",
    "FloatToppedUp",
    "FloatWithdrawn",
    "FloatDrawn",
    "FloatRefunded",
]
CONFIG_INITIALIZED = "ConfigInitialized"
ALL_EVENTS = VARIANTS + [CONFIG_INITIALIZED]
SELECTORS = {hashlib.sha256(f"vesting::{v}".encode()).hexdigest()[:16]: v for v in ALL_EVENTS}
CONFIG_INITIALIZED_SELECTOR = hashlib.sha256(f"vesting::{CONFIG_INITIALIZED}".encode()).hexdigest()[:16]
B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"

def b58(b):
    n = int.from_bytes(b, "big"); s = ""
    while n: n, r = divmod(n, 58); s = B58[r] + s
    return "1" * (len(b) - len(b.lstrip(b"\0"))) + s

def b58dec(s):
    n = 0
    for c in s:
        n = n * 58 + B58.index(c)
    return n.to_bytes(32, "big")

_id = 0
def rpc(method, *params, log=True):
    global _id; _id += 1
    body = {"jsonrpc": "2.0", "id": _id, "method": method, "params": list(params)}
    if log: print(f">>> {json.dumps(body)}")
    req = urllib.request.Request(URL, json.dumps(body).encode(), {"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        resp = json.load(r)
    if log:
        txt = json.dumps(resp)
        print(f"<<< {txt if len(txt) < 1500 else txt[:1500] + ' …(' + str(len(txt)) + ' bytes)'}")
    if "error" in resp: raise RuntimeError(resp["error"])
    return resp["result"]

class R:
    def __init__(s, b): s.b, s.i = b, 0
    def take(s, n): v = s.b[s.i:s.i + n]; s.i += n; return v
    def u8(s): return s.take(1)[0]
    def u16(s): return struct.unpack("<H", s.take(2))[0]
    def u32(s): return struct.unpack("<I", s.take(4))[0]
    def u64(s): return struct.unpack("<Q", s.take(8))[0]
    def u128(s): return int.from_bytes(s.take(16), "little")
    def acc(s): return b58(s.take(32))

def ts(ms): return datetime.datetime.fromtimestamp(ms / 1000, datetime.timezone.utc).strftime("%Y-%m-%d %H:%M:%SZ")

def decode(data, selector=None):
    if selector == CONFIG_INITIALIZED_SELECTOR:
        r = R(data)
        out = {
            "kind": CONFIG_INITIALIZED,
            "config": r.acc(),
            "token_program": r.acc(),
        }
        if r.i != len(data):
            out["trailing_bytes"] = len(data) - r.i
        return out
    r = R(data); out = {"schedule": r.acc()}
    tag = r.u8(); kind = VARIANTS[tag] if tag < len(VARIANTS) else f"?{tag}"; out["kind"] = kind
    if kind == "Created":
        out.update(creator=r.acc(), beneficiary=r.acc(), token=r.acc(), total=r.u128())
        k = r.u8()
        if k == 0: out["schedule_kind"] = dict(type="CliffLinear", start=ts(r.u64()), cliff=ts(r.u64()), end=ts(r.u64()))
        elif k == 1: out["schedule_kind"] = dict(type="Linear", start=ts(r.u64()), end=ts(r.u64()))
        else:
            n = r.u32(); out["schedule_kind"] = dict(type="Milestone", tranches=[r.u128() for _ in range(n)])
        out.update(cancelable=bool(r.u8()), transferable=bool(r.u8()),
                   cancel_authority=r.acc(), milestone_authority=r.acc(), at=ts(r.u64()))
    elif kind == "Claimed":
        out.update(amount=r.u128(), to_private=bool(r.u8()), claimed_total=r.u128(), at=ts(r.u64()))
    elif kind == "Cancelled":
        out.update(vested_at_cancel=r.u128(), refund=r.u128(), at=ts(r.u64()))
    elif kind == "MilestoneSignalled":
        out.update(index=r.u16(), amount=r.u128(), at=ts(r.u64()))
    elif kind == "BeneficiaryTransferred":
        out.update(old=r.acc(), new=r.acc(), at=ts(r.u64()))
    elif kind == "MadeIrrevocable":
        out["at"] = ts(r.u64())
    elif kind == "FloatToppedUp":
        out.update(payer=r.acc(), amount=r.u128(), float_total=r.u128())
    elif kind == "FloatWithdrawn":
        out.update(recipient=r.acc(), amount=r.u128(), at=ts(r.u64()))
    elif kind == "FloatDrawn":
        out.update(recipient=r.acc(), amount=r.u128(), float_remaining=r.u128(), at=ts(r.u64()))
    elif kind == "FloatRefunded":
        out.update(recipient=r.acc(), amount=r.u128(), at=ts(r.u64()))
    else:
        # Unknown future variant: skip the remaining tail instead of misreading `at`.
        out["unknown_bytes"] = len(data) - r.i
        r.i = len(data)
    if r.i != len(data): out["trailing_bytes"] = len(data) - r.i
    return out

def show(ev):
    data = base64.b64decode(ev["data"])
    sel = ev["selector"]
    d = decode(data, selector=sel) if ev["program_account_id"] == VEST else {}
    if d and SELECTORS.get(sel) != d.get("kind"):
        d["selector_mismatch"] = SELECTORS.get(sel)
    return d


def parse_tx_row(line):
    """Parse one TSV line from either the 4-column legacy format (vest-txs.tsv) or
    the 6-column Ag79c format (txs-ag79c-*.tsv). Returns a dict describing the row."""
    parts = line.rstrip("\n").split("\t")
    if len(parts) == 4:
        label, block, txh, expected = parts
        return {
            "label": label,
            "block": int(block),
            "tx": txh,
            "expected": expected,
            "format": "legacy",
            "kind": expected.split()[0] if expected.split() else "",
            "count": None,
            "checks": "",
        }
    parts += [""] * (6 - len(parts))
    label, block, txh, kind, count, checks = parts[:6]
    exp_text = f"{kind} x{count}" + (f" ({checks})" if checks else "")
    return {
        "label": label,
        "block": int(block),
        "tx": txh,
        "expected": exp_text,
        "format": "ag79c",
        "kind": kind,
        "count": int(count) if count else 0,
        "checks": checks,
    }


def main(argv=None):
    global URL, TXS, VEST
    args = parse_args(argv)
    URL = args.indexer_url
    TXS = args.tx_lists
    VEST = args.program
    print(f"# getEvents read-back of Vest ({VEST}) from {URL}, run {datetime.datetime.now(datetime.timezone.utc).isoformat()}")
    print("# selectors: " + ", ".join(f"{v}={k}" for k, v in SELECTORS.items()))
    status = rpc("getStatus")
    tip = rpc("getLastFinalizedBlockId")
    print(f"# indexer status: {json.dumps(status)}  last finalized LEZ block: {tip}\n")

    # 1. Program-wide range scan, 1000-block windows (MAX_EVENT_QUERY_BLOCK_SPAN).
    print("## 1. Range scan: every event emitted by the Vest program, block 1 .. tip")
    by_tx = {}; frm = 1
    while tip and frm <= tip:
        to = min(frm + 999, tip)
        res = rpc("getEvents", {"from_block": frm, "to_block": to, "program_account_id": VEST}, log=False)
        print(f">>> getEvents {{from_block:{frm}, to_block:{to}, program_account_id:{VEST}}} -> {len(res)} events")
        for ev in res:
            d = show(ev); by_tx.setdefault(ev["tx_hash"], []).append((ev, d))
            print(f"    block {ev['block_id']} tx#{ev['tx_index']} {ev['tx_hash']} selector {ev['selector']} {json.dumps(d)}")
        frm = to + 1

    # 2. Point queries by tx hash for each live transaction.
    print("\n## 2. Point query per live transaction (getEvents {tx_hash})")
    rows = []
    for tx_path in TXS:
        print(f"# list: {tx_path}")
        with open(tx_path, "r", encoding="utf-8") as fh:
            for line in fh:
                if not line.strip() or line.startswith("#"): continue
                row = parse_tx_row(line)
                label, block, txh, expected = row["label"], row["block"], row["tx"], row["expected"]
                if "…" in txh:
                    pre, suf = txh.split("…", 1)
                    matches = [h for h in by_tx if h.startswith(pre) and h.endswith(suf)]
                    if len(matches) != 1:
                        rows.append((label, block, txh, expected, "NOT INDEXED", f"{len(matches)} matches in range scan"))
                        continue
                    txh = matches[0]
                err = None
                try:
                    res = rpc("getEvents", {"tx_hash": txh})
                except Exception as e:
                    res = None; err = e.args[0] if e.args else e; print(f"    error: {err}")
                vest = [e for e in (res or []) if e["program_account_id"] == VEST]
                decoded = [show(ev) for ev in vest]
                for ev, d in zip(vest, decoded):
                    print(f"    decoded: block {ev['block_id']} {json.dumps(d)}")
                if vest:
                    ev, d = vest[0], decoded[0]
                    amt = d.get("amount", d.get("refund", d.get("total", "")))
                    status_ = "FOUND"
                    if d["kind"] == CONFIG_INITIALIZED:
                        detail = f"{d['kind']} config {d['config'][:8]}… token_program {d['token_program'][:8]}…"
                    else:
                        detail = f"{d['kind']} schedule {d['schedule'][:8]}… amount {amt}"
                    if d.get("to_private"): detail += " to_private"
                    detail += f" block {ev['block_id']}"
                    if len(vest) > 1: detail += f" (+{len(vest)-1} more Vest events)"
                    problems = []
                    if row["format"] == "legacy":
                        exp = expected.split()
                        if exp and exp[0] != d["kind"]: problems.append(f"kind {d['kind']} != {exp[0]}")
                        nums = [int(x) for x in exp[1:] if x.isdigit()]
                        if d["kind"] == "MilestoneSignalled" and nums:
                            if d.get("index") != nums[0]: problems.append(f"index {d.get('index')} != {nums[0]}")
                            if len(nums) > 1 and d.get("amount") != nums[1]: problems.append(f"amount {d.get('amount')} != {nums[1]}")
                        elif nums and amt != nums[0]: problems.append(f"amount {amt} != {nums[0]}")
                        if "to_private" in exp and not d.get("to_private"): problems.append("to_private false")
                        if block and ev["block_id"] != block: problems.append(f"block {ev['block_id']} != log block {block}")
                    else:
                        if row["kind"] and any(item["kind"] != row["kind"] for item in decoded):
                            problems.append(f"kind {d['kind']} != {row['kind']}")
                        if row["count"] is not None and len(vest) != row["count"]:
                            problems.append(f"count {len(vest)} != {row['count']}")
                        if block and ev["block_id"] != block:
                            problems.append(f"block {ev['block_id']} != log block {block}")
                        for kv in filter(None, row["checks"].split(",")):
                            k, v = kv.split("=", 1)
                            targets = decoded if k == "token" else decoded[:1]
                            for item in targets:
                                if k == "schedule_hex":
                                    got, want = b58dec(item["schedule"]).hex(), v
                                elif k in ("to_private", "transferable", "cancelable"):
                                    got, want = item.get(k), bool(int(v))
                                elif v.isdigit():
                                    got, want = item.get(k), int(v)
                                else:
                                    got, want = item.get(k), v
                                if got != want:
                                    problems.append(f"{k} {got} != {want}")
                    if problems: status_ = "MISMATCH"; detail += " [" + "; ".join(problems) + "]"
                elif row["format"] == "ag79c" and row["kind"] == "none" and res is not None:
                    status_ = "FOUND"; detail = f"no Vest event (expected none), block {block}"
                elif tip is None or (block and block > tip):
                    status_ = "PENDING"; detail = f"block {block} not yet finalized on Bedrock (indexer tip {tip})"
                elif res is None:
                    status_ = "NOT INDEXED"; detail = f"block {block} <= tip {tip} but the indexer does not know the tx: {err}"
                else:
                    status_ = "NO EVENT"; detail = f"tx indexed in block <= tip {tip}; getEvents returned {len(res)} event(s), none from Vest"
                rows.append((label, block, txh, expected, status_, detail))

    print("\n## 3. Summary (live transaction -> event)")
    print(f"{'label':24} {'block':>5}  {'status':8}  expected / found")
    for label, block, txh, expected, st, detail in rows:
        print(f"{label:24} {block:>5}  {st:8}  expected {expected}; {detail}")
    n = {s: sum(1 for r in rows if r[4] == s) for s in ("FOUND", "MISMATCH", "NO EVENT", "NOT INDEXED", "PENDING")}
    print(f"\n# totals: {n}; Vest events in range scan: {sum(len(v) for v in by_tx.values())}")


if __name__ == "__main__":
    main()
