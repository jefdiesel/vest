#!/usr/bin/env python3
"""Read Vest events from a LEZ indexer_service (getEvents), decode them with the kit's decoder
(tools/indexer/query-vest-events.py) and check each one against docs/EVENTS.md and against the
transaction it came from. Read-only.

Usage: verify-events.py INDEXER_URL PROGRAM_ID FROM_BLOCK TX_LIST.tsv OUT_PREFIX [SEQUENCER_URL]
TX_LIST columns (tab): label, block (0 = unknown), tx id (or prefix…suffix), kind, count, checks (k=v,...)
"""
import base64, datetime, hashlib, importlib.util, json, os, struct, sys, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("kit", os.path.join(HERE, "..", "tools", "indexer", "query-vest-events.py"))
kit = importlib.util.module_from_spec(spec); spec.loader.exec_module(kit)

URL, PROGRAM, FROM, TXS, OUT = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4], sys.argv[5]
SEQ = sys.argv[6] if len(sys.argv) > 6 else "https://testnet.lez.logos.co"
kit.VEST = PROGRAM
sel = lambda v: hashlib.sha256(f"vesting::{v}".encode()).hexdigest()[:16]
CONFIG_SEL = sel("ConfigInitialized")
# data length = 32 (schedule) + the EVENTS.md size of the core event
SIZES = {
    "Claimed": 42,
    "Cancelled": 41,
    "MilestoneSignalled": 27,
    "BeneficiaryTransferred": 73,
    "MadeIrrevocable": 9,
    "FloatToppedUp": 65,
    "FloatWithdrawn": 57,
    "FloatDrawn": 73,
    "FloatRefunded": 57,
}
log = open(OUT + ".log", "w")
def P(*a):
    s = " ".join(str(x) for x in a); print(s); log.write(s + "\n")

_id = 0
def rpc(url, method, *params):
    global _id; _id += 1
    body = {"jsonrpc": "2.0", "id": _id, "method": method, "params": list(params)}
    req = urllib.request.Request(url, json.dumps(body).encode(), {"content-type": "application/json", "user-agent": "curl/8"})
    for attempt in range(4):
        try:
            with urllib.request.urlopen(req, timeout=60) as r: return body, json.load(r)
        except Exception as e:
            err = e
    raise err

_blocks, _txs = {}, {}
def seq_block(n):
    if n not in _blocks:
        b = base64.b64decode(rpc(SEQ, "getBlock", n)[1]["result"])
        _blocks[n] = (struct.unpack("<Q", b[:8])[0], struct.unpack("<Q", b[72:80])[0], b)
    return _blocks[n]
def seq_tx(h):
    if h not in _txs:
        r = rpc(SEQ, "getTransaction", h)[1].get("result")
        _txs[h] = base64.b64decode(r[0]) if r else None
    return _txs[h]
def b58dec(s):
    n = 0
    for c in s: n = n * 58 + kit.B58.index(c)
    return n.to_bytes(32, "big")

def decode(ev):
    data = base64.b64decode(ev["data"])
    if ev["selector"] == CONFIG_SEL:
        return {"kind": "ConfigInitialized", "config": kit.b58(data[:32]), "token_program": kit.b58(data[32:64]), "_len": len(data)}
    d = kit.decode(data); d["_len"] = len(data); return d

def check(ev, d):
    """Checks against EVENTS.md and against the sequencer's copy of the transaction."""
    p = []
    data = base64.b64decode(ev["data"]); k = d["kind"]
    if ev["program_account_id"] != PROGRAM: p.append("emitter is not the Vest program")
    if ev["selector"] != sel(k): p.append(f"selector {ev['selector']} != sha256(vesting::{k})[:8] {sel(k)}")
    if k == "ConfigInitialized": want = 64
    elif k == "Created":
        sk = d["schedule_kind"]; want = 32 + {"Linear": 204, "CliffLinear": 212}.get(sk["type"], 192 + 16 * len(sk.get("tranches", [])))
    else: want = 32 + SIZES.get(k, -1)
    if len(data) != want: p.append(f"data is {len(data)} bytes, EVENTS.md says {want}")
    if d.get("trailing_bytes"): p.append("trailing bytes")
    if k == "Created" and d["schedule_kind"]["type"] == "Milestone" and sum(d["schedule_kind"]["tranches"]) != d["total"]:
        p.append("tranches do not add up to total")
    # the transaction on the sequencer: exists, and carries the schedule (or config) account
    tx = seq_tx(ev["tx_hash"])
    acct = data[:32]
    if tx is None: p.append("sequencer does not know the tx")
    elif acct not in tx: p.append("schedule account not in the transaction")
    bid, bts, braw = seq_block(ev["block_id"])
    if bid != ev["block_id"]: p.append("sequencer block id differs")
    elif tx is not None and tx not in braw: p.append("transaction not in the sequencer's block " + str(bid))
    if "at" in d:
        at = int(datetime.datetime.strptime(d["at"], "%Y-%m-%d %H:%M:%SZ").replace(tzinfo=datetime.timezone.utc).timestamp())
        d["_block_time"] = kit.ts(bts)
        d["_at_minus_block_s"] = at - bts // 1000   # informational: `at` is the effective time the transaction carries
    return p

P(f"# Vest events read back with getEvents, program {PROGRAM}, run {datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')}")
b, r = rpc(URL, "getStatus"); P(">>>", json.dumps(b)); P("<<<", json.dumps(r)); status = r["result"]
b, r = rpc(URL, "getLastFinalizedBlockId"); P(">>>", json.dumps(b)); P("<<<", json.dumps(r)); tip = r["result"]
b, r = rpc(SEQ, "getLastBlockId"); P(f"# sequencer {SEQ} getLastBlockId -> {r.get('result')}")
b, r = rpc(SEQ, "getEvents", {"from_block": FROM, "to_block": FROM + 10, "program_account_id": PROGRAM}); P(f"# sequencer getEvents -> {json.dumps(r)}")

P(f"\n## 1. Range scan, blocks {FROM} .. {tip} (1000 blocks per request)")
events = []; frm = FROM
while frm <= tip:
    to = min(frm + 999, tip)
    b, r = rpc(URL, "getEvents", {"from_block": frm, "to_block": to, "program_account_id": PROGRAM})
    res = r["result"]; P(">>>", json.dumps(b)); P(f"<<< {len(res)} events")
    for ev in res: P("   ", json.dumps(ev))
    events += res; frm = to + 1

P("\n## 2. Every event decoded and checked")
by_tx = {}; bad = 0; kinds = {}; okkinds = {}
for ev in events:
    try:
        d = decode(ev); probs = check(ev, d)
    except Exception as e:
        d = {"kind": "?"}; probs = [f"decode/check error: {e!r}"]
    kinds[d["kind"]] = kinds.get(d["kind"], 0) + 1
    if probs: bad += 1
    else: okkinds[d["kind"]] = okkinds.get(d["kind"], 0) + 1
    by_tx.setdefault(ev["tx_hash"], []).append((ev, d, probs))
    P(f"block {ev['block_id']} tx#{ev['tx_index']} {ev['tx_hash']} sel {ev['selector']} {'OK' if not probs else 'PROBLEM ' + '; '.join(probs)} {json.dumps({k: v for k, v in d.items() if not k.startswith('_')})}")
dl = [d["_at_minus_block_s"] for h in by_tx for ev, d, p in by_tx[h] if "_at_minus_block_s" in d]
if dl: P(f"# `at` minus the block's own timestamp, seconds: min {min(dl)}, max {max(dl)}; events more than 900 s before their block: {sum(1 for x in dl if x < -900)}")
P(f"# events: {len(events)} in {len(by_tx)} transactions; by kind {json.dumps(kinds)}; passing every check {json.dumps(okkinds)}; with a problem: {bad}")

P("\n## 3. Listed transactions")
rows = []
for line in open(TXS):
    if not line.strip() or line.startswith("#"): continue
    f = line.rstrip("\n").split("\t"); f += [""] * (6 - len(f))
    label, block, txh, kind, count, checks = f; block = int(block); count = int(count)
    if "…" in txh:
        pre, suf = txh.split("…"); m = [h for h in by_tx if h.startswith(pre) and h.endswith(suf)]
        if len(m) != 1: rows.append((label, block, txh, kind, "NOT FOUND", f"{len(m)} matches in the scan", [])); continue
        txh = m[0]
    b, r = rpc(URL, "getEvents", {"tx_hash": txh}); P(">>>", json.dumps(b))
    if "error" in r: P("<<<", json.dumps(r)); res = None
    else:
        res = r["result"]; P(f"<<< {len(res)} events" + ("" if len(res) > 4 else " " + json.dumps(res)))
    vest = [e for e in (res or []) if e["program_account_id"] == PROGRAM]
    if not vest:
        if block and block > tip: st, det = "PENDING", f"block {block} not final yet (indexer at {tip})"
        elif kind == "none": st, det = "OK", "no Vest event, as expected"
        else: st, det = "MISSING", f"no Vest event; reply {json.dumps(r)[:200]}"
        rows.append((label, block, txh, kind, st, det, [])); continue
    probs = []; ds = []
    for ev in vest:
        d = decode(ev); ds.append(d); probs += check(ev, d)
        if d["kind"] != kind: probs.append(f"kind {d['kind']} != {kind}")
        if block and ev["block_id"] != block: probs.append(f"block {ev['block_id']} != {block}")
    if len(vest) != count: probs.append(f"{len(vest)} events != {count}")
    if len({d.get("schedule") for d in ds}) != len(ds): probs.append("schedule ids repeat")
    d = ds[0]
    for kv in filter(None, checks.split(",")):
        k, v = kv.split("=")
        for d in (ds if k in ("token",) else ds[:1]):
            if k == "schedule_hex": got, want = b58dec(d["schedule"]).hex(), v
            elif k in ("to_private", "transferable", "cancelable"): got, want = d.get(k), bool(int(v))
            elif v.isdigit(): got, want = d.get(k), int(v)
            else: got, want = d.get(k), v
            if got != want: probs.append(f"{k} {got} != {want}")
    d = ds[0]
    rows.append((label, vest[0]["block_id"], txh, kind, "OK" if not probs else "MISMATCH", "; ".join(dict.fromkeys(probs)), ds))

P("\n## 4. Summary")
for label, block, txh, kind, st, det, ds in rows:
    P(f"{label:28} {block:>6} {st:9} {kind:22} x{len(ds):<3} {txh} {det}")
n = {}
for r_ in rows: n[r_[4]] = n.get(r_[4], 0) + 1
P(f"# listed transactions: {json.dumps(n)}")
json.dump({"status": status, "tip": tip, "events": len(events), "kinds": kinds, "ok_kinds": okkinds, "bad": bad,
           "rows": [dict(label=a, block=b_, tx=c, kind=k_, status=s, detail=dt, events=[{k: v for k, v in x.items()} for x in e]) for a, b_, c, k_, s, dt, e in rows],
           "all": [dict(block=ev["block_id"], tx_index=ev["tx_index"], tx=ev["tx_hash"], selector=ev["selector"], problems=p, **d) for h in by_tx for ev, d, p in by_tx[h]]},
          open(OUT + ".json", "w"), indent=1)
