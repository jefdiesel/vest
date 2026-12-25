// Checks the Vesting mini-app's own logic (qml/logic.mjs, which qml/Main.qml imports), since
// the QML engine cannot run in CI. Run with: node --test miniapp/logic.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import * as L from "./qml/logic.mjs";
import * as SDK from "./qml/NamesWalletSDK.mjs";
import { readFileSync } from "node:fs";

const check = (label, got, want) => {
  test(label, () => assert.deepStrictEqual(got, want));
};
const NOW = Date.UTC(2026, 10, 20, 12, 0, 0);
const DAY = 86400000;
const ID = "Baaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"; // 34 base58 chars
const CLIFF = { id: "A", kind: "cliff-linear", total: "2000000", claimed: "0", start: NOW - 180 * DAY, cliff: NOW + 3 * DAY, end: NOW + 730 * DAY };
const LINEAR = { id: "B", kind: "linear", total: "1000000", claimed: "200000", start: NOW - 100 * DAY, cliff: 0, end: NOW + 264 * DAY };
// The date on this computer (dateText is local since 0.10.2), written another way for the checks.
const ymd = (ms) => { const d = new Date(ms); return [d.getFullYear(), String(d.getMonth() + 1).padStart(2, "0"), String(d.getDate()).padStart(2, "0")].join("-"); };
const MILE = { id: "C", kind: "milestone", total: "400000", claimed: "100000", tranches: ["100000", "100000", "100000", "100000"], signalled: [true, true, false, false] };

// ── Formatting ────────────────────────────────────────────────────────────────────────
check("grouped", [L.grouped("2000000"), L.grouped("12"), L.grouped("x")], ["2,000,000", "12", "x"]);
check("amountText", L.amountText("1000000", "LEZ"), "1,000,000 LEZ");
check("short", [L.short("ABCDEF1234567890WXYZ"), L.short("short")], ["ABCDEF…WXYZ", "short"]);
check("dateText", L.dateText(NOW), ymd(NOW));
check("parseDate", L.parseDate("2026-11-23"), Date.UTC(2026, 10, 23));
check("inText", [L.inText(0, NOW), L.inText(3 * DAY, NOW), L.inText(5 * 3600000, NOW), L.inText(90000, NOW)], ["now", "in 3 days", "in 5 h", "in 2 min"]);

// ── Decimal comparison ────────────────────────────────────────────────────────────────
check("atLeast", [L.atLeast("10", "2"), L.atLeast("9", "10"), L.atLeast("0002", "2")], [true, false, true]);
check("above", [L.above("10", "2"), L.above("2", "2")], [true, false]);

// ── Vesting maths (amounts are exact decimal strings) ────────────────────────────────
check("cliff-linear: nothing before the cliff", [L.vested(CLIFF, NOW), L.claimable(CLIFF, NOW), L.locked(CLIFF, NOW)], ["0", "0", "2000000"]);
const atCliff = L.claimable(CLIFF, CLIFF.cliff);
check("cliff-linear: a lump at the cliff", [L.above(atCliff, "0"), L.above("2000000", atCliff)], [true, true]);
check("cliff-linear: fully vested at the end", [L.claimable(CLIFF, CLIFF.end), L.locked(CLIFF, CLIFF.end)], ["2000000", "0"]);
check("linear: halfway", [L.vested(LINEAR, LINEAR.start + 182 * DAY), L.claimable(LINEAR, LINEAR.start + 182 * DAY), L.locked(LINEAR, LINEAR.start + 182 * DAY)], ["500000", "300000", "500000"]);
check("linear: clamps before start and after end", [L.claimable(LINEAR, LINEAR.start - DAY), L.claimable(LINEAR, LINEAR.end + DAY)], ["0", "800000"]);
check("milestone: signalled tranches only", [L.vested(MILE, NOW), L.claimable(MILE, NOW), L.locked(MILE, NOW)], ["200000", "100000", "200000"]);
check("milestone: all signalled", L.claimable({ ...MILE, signalled: [true, true, true, true] }, NOW), "300000");
check("cancelled freezes vested", L.vested({ ...LINEAR, cancelled: true, vestedAtCancel: "500000" }, LINEAR.start + 300 * DAY), "500000");

// ── Fixed cases from core/tests/unit.rs (so the two cannot drift) ───────────────────
const lin = (total, start, end) => ({ kind: "linear", total: String(total), claimed: "0", start: String(start), cliff: "0", end: String(end) });
const cliffS = (total, start, cliff, end) => ({ kind: "cliff-linear", total: String(total), claimed: "0", start: String(start), cliff: String(cliff), end: String(end) });
const L1000 = lin(1000, 1000, 2000);
check("core: linear_vesting_is_exact_and_monotone", [999, 1000, 1001, 1500, 1999, 2000].map(t => L.vested(L1000, t)), ["0", "0", "1", "500", "999", "1000"]);
check("core: linear at u64::MAX", L.vested(L1000, "18446744073709551615"), "1000");
const C1200 = cliffS(1200, 100, 400, 1000);
check("core: cliff_linear_waits_then_unlocks_at_cliff", [399, 400, 700, 1000].map(t => L.vested(C1200, t)), ["0", "400", "800", "1200"]);
const Cplain = cliffS(1000, 100, 100, 1100);
check("core: cliff equal to start", [100, 600].map(t => L.vested(Cplain, t)), ["0", "500"]);
const U128 = "340282366920938463463374607431768211455", U64 = "18446744073709551615";
const HALF = ((BigInt(1) << BigInt(127)) - (BigInt(1) << BigInt(63)) - BigInt(1)).toString();
const HUGE = lin(U128, 0, U64);
check("core: u128::MAX total, no overflow", L.vested(HUGE, U64), U128);
check("core: (2^128-1)/(2^64-1) exact at half", L.vested(HUGE, "9223372036854775807"), HALF);
// BigInt path (Node) and the decimal-limb fallback (QML) must give identical results.
const triples = [["1000", "1", "1000"], ["1000", "500", "1000"], ["1200", "300", "900"], [U128, "9223372036854775807", U64], [U128, "18446744073709551614", U64], ["7", "3", "2"], ["100", "1", "3"]];
check("BigInt path available", L.HAS_BIGINT, true);
check("mulDivFloor matches core cases", triples.map(x => L.mulDivFloor(...x)), ["1", "500", "400", HALF, ((BigInt(U128) * (BigInt(U64) - BigInt(1))) / BigInt(U64)).toString(), "10", "33"]);
check("BigInt path == QML limb fallback", triples.map(x => L.mulDivFloorString(...x)), triples.map(x => L.mulDivFloor(...x)));

// ── Next unlock ───────────────────────────────────────────────────────────────────────
const nu = L.nextUnlock(CLIFF, NOW);
check("next unlock: date + in 3 days", [nu.at, L.dateText(nu.at), /in 3 days/.test(nu.text), /Cliff on/.test(nu.text)], [CLIFF.cliff, ymd(CLIFF.cliff), true, true]);
check("next unlock: milestone has no date", [/milestone 3/.test(L.nextUnlock(MILE, NOW).text), L.nextUnlock(MILE, NOW).at], [true, 0]);
check("next unlock: all unlocked", L.nextUnlock({ ...MILE, signalled: [true, true, true, true] }, NOW).text, "All milestones unlocked.");

// ── Accounts (addresses or LNS names; the module resolves names) ───────────────────
const HEXID = "0a".repeat(32);
check("account kinds", [L.accountKind("Public/" + ID), L.accountKind("Private/" + ID), L.accountKind(HEXID), L.accountKind(ID), L.accountKind("alice"), L.accountKind("not an account!")], ["base58", "base58", "hex", "base58", "name", ""]);
check("account: names and addresses pass", [L.problemAccount("alice"), L.problemAccount(HEXID), L.problemAccount("Private/" + ID)], ["", "", ""]);
check("account: junk and empty refused", [/not an address/.test(L.problemAccount("b@d!")), /Enter/.test(L.problemAccount("  "))], [true, true]);
check("account: bad base58 after a prefix refused", L.problemAccount("Public/bad!0OIl") !== "", true);

// ── Creation validation ───────────────────────────────────────────────────────────────
const valid = (kind, extra) => ({ kind, beneficiary: "Public/" + ID, token: "LEZ", amount: "1000000", start: NOW, cliff: NOW + 30 * DAY, end: NOW + 365 * DAY, tranches: [], cancelable: true, transferable: false, ...extra });
check("validateCreate: valid kinds", [L.validateCreate(valid("cliff-linear")).ok, L.validateCreate(valid("linear")).ok, L.validateCreate(valid("milestone", { tranches: ["250000", "750000"] })).ok], [true, true, true]);
check("validateCreate: bad kind", L.validateCreate(valid("other")).ok, false);
check("validateCreate: bad beneficiary", L.validateCreate(valid("linear", { beneficiary: "no pe!" })).ok, false);
check("validateCreate: a name or hex beneficiary", [L.validateCreate(valid("linear", { beneficiary: "alice" })).ok, L.validateCreate(valid("linear", { beneficiary: HEXID })).ok], [true, true]);
check("validateCreate: token is LEZ or a definition", [L.validateCreate(valid("linear", { token: HEXID })).ok, L.validateCreate(valid("linear", { token: "DOGE" })).ok], [true, false]);
check("validateCreate: bad amount", L.validateCreate(valid("linear", { amount: "-1" })).ok, false);
check("validateCreate: bad dates", [L.validateCreate(valid("linear", { end: NOW - DAY })).ok, L.validateCreate(valid("cliff-linear", { cliff: NOW - DAY })).ok], [false, false]);
check("validateCreate: milestone needs tranches", [L.validateCreate(valid("milestone")).ok, L.validateCreate(valid("milestone", { tranches: ["0"] })).ok], [false, false]);
check("validateCreate: bad authority", L.validateCreate(valid("linear", { cancelAuthority: "b@d" })).ok, false);

// ── Pre-claim confirmation ────────────────────────────────────────────────────────────

// ── LNS names: the module's name book is {hex account: name} ─────────────────────
const NAMES = { [HEXID]: "alice" };
check("nameOf", [L.nameOf(HEXID, NAMES), L.nameOf(HEXID.toUpperCase(), NAMES), L.nameOf("0b".repeat(32), NAMES)], ["alice", "alice", ""]);
check("labelled", [L.labelled(HEXID, NAMES), L.labelled("0b".repeat(32), {})], ["alice · " + L.short(L.base58Of(HEXID)), L.short(L.base58Of("0b".repeat(32)))]);
check("accountInput passes names and accounts through", [L.accountInput("  alice ").account, L.accountInput("Private/" + ID).ok], ["alice", true]);
check("accountInput refuses junk", L.accountInput("not a name!").ok, false);
check("resolvedLines", L.resolvedLines([{ name: "alice", base58: ID }]), ["alice resolves to " + ID + "."]);

// ── Module replies ───────────────────────────────────────────────────────────────
check("reply: plain, once and twice encoded", [L.reply('{"ok":true,"id":1}').id, L.reply(JSON.stringify('{"ok":true,"id":2}')).id, L.reply({ ok: false, error: "x" }).error], [1, 2, "x"]);
check("reply: a missing module", [L.reply("Module not connected: vesting").ok, L.reply("Module not connected: vesting").missing], [false, true]);
const refused = L.reply(JSON.stringify({ error: "Call refused", message: "expected integer at arg0, got number", method: "pre_claim_summary", module: "vesting" }));
check("reply: the host's refusal is shown, not 'no answer'", [refused.ok, refused.error], [false, "Basecamp refused the call (pre_claim_summary): expected integer at arg0, got number"]);
check("reply: an error object without ok or message", [L.reply({ error: "boom" }).ok, /boom/.test(L.reply({ error: "boom" }).error), /No answer/.test(L.reply({ error: "boom" }).error)], [false, true, false]);
check("reply: a missing module as an error object", L.reply({ error: "Module not connected", module: "vesting" }).missing, true);
check("reply: the module's detail stays with the answer (shown only under Technical details)", L.reply(JSON.stringify({ ok: false, error: "Still busy. Try again in a minute.", detail: "HTTP 429: Rate limited" })).detail, "HTTP 429: Rate limited");
check("reply: an HTML body from the edge is never the message", (() => { const r = L.reply("<!DOCTYPE html><html><body>Error 1015 rate limited</body></html>"); return [r.ok, /<|html/i.test(r.error)]; })(), [false, false]);
check("reply: no answer", [L.reply("").ok, /No answer/.test(L.reply(undefined).error)], [false, true]);

// ── The module's data ─────────────────────────────────────────────────────────────
const ROW = { id: 3, kind: { type: "cliff-linear", start: 1, cliff: 5, end: 9 }, token: "0".repeat(64), total: "9", claimed: "0", signalled: [], mine: { beneficiary: true } };
const flat = L.fromModule(ROW);
check("fromModule flattens the kind", [flat.kind, flat.start, flat.cliff, flat.end, flat.tokenLabel, flat.mine.beneficiary, flat.id], ["cliff-linear", 1, 5, 9, "LEZ", true, 3]);
check("fromModule: milestone tranches", L.fromModule({ kind: { type: "milestone", tranches: ["4", "6"] }, signalled: [true, false] }).tranches, ["4", "6"]);
check("fromModule: maths work on the adapted row", L.claimable(flat, 9), "9");
const made = L.toCreateRow({ kind: "cliff-linear", beneficiary: " alice ", token: "LEZ", amount: "100", start: 1, cliff: 2, end: 3, cancelable: true, transferable: false, cancelAuthority: "", milestoneAuthority: "bob" }, HEXID);
check("toCreateRow", made, { creator: HEXID, beneficiary: "alice", token: "LEZ", total: "100", kind: { type: "cliff-linear", start: 1, end: 3, cliff: 2 }, cancelable: true, transferable: false, cancel_authority: null, milestone_authority: "bob" });
check("toCreateRow: milestone total is the tranche sum", L.toCreateRow({ kind: "milestone", beneficiary: "a", token: "LEZ", tranches: ["40", "60"] }, HEXID).total, "100");

// ── Batch creation ──────────────────────────────────────────────────────────────────

// ── Every module call passes text: Basecamp refuses a QML number for an integer parameter ──
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const calls = [...qml.matchAll(/\b(?:call|write)\((?:"[^"]*"(?:\s*\+\s*[^,]+)?,\s*)?"(\w+)",\s*(\[[^\]]*\]|\w+)/g)];
  check("Main.qml calls the module", calls.length >= 12, true);
  check("no module call passes a Number(…)", calls.filter(([, , args]) => /Number\(/.test(args)).map(([, m]) => m), []);
  check("ids handed to calls are made with String(…)", [...qml.matchAll(/\bid = (\w+)\(/g)].map(m => m[1]).filter(f => f !== "String"), []);
}

// ── Plain words on the screen ────────────────────────────────────────────────────
check("toBase: LEZ to whole units (0 decimals default) and explicit decimals, exact", [
  L.toBase("1000"), L.toBase("1,000"), L.toBase("2"), L.toBase("0.5"), L.toBase("100."), L.toBase("x"), L.toBase(""), L.toBase("0"),
  L.toBase("0.5", 9), L.toBase(".000000001", 9), L.toBase("1.0000000001", 9)
], ["1000", "1000", "2", "", "", "", "", "", "500000000", "1", ""]);
check("toBase: token decimals", L.toBase("1.5", 2), "150");
check("isFinished", [L.isFinished({ total: "10", claimed: "10", claimable: "0" }), L.isFinished({ total: "10", claimed: "3", claimable: "1" }), L.isFinished({ total: "10", claimed: "3", claimable: "0", cancelled: true })], [true, false, true]);
// A cancelled schedule: the program keeps what had vested by the cancel claimable (core
// CancelRecord.vested_at_cancel); nothing is locked and nothing more vests.
const CANCELLED = { id: 0, total: "1000000", claimed: "652652", claimable: "231", claimable_display: "0.000000231 LEZ", cancelled: true, cancelled_at: Date.UTC(2026, 10, 20, 21, 5), refund: "347117", refund_display: "0.000347117 LEZ" };
check("cancelled: status line, row, still claimable", [L.statusLine(CANCELLED), L.rowState(CANCELLED), L.isClosed(CANCELLED), L.isFinished(CANCELLED)],
  ["Cancelled on " + ymd(CANCELLED.cancelled_at) + ". 0.000347117 LEZ went back to the creator.", "Cancelled · 0.000000231 LEZ to claim", true, false]);
check("cancelled and claimed out", [L.rowState({ ...CANCELLED, claimable: "0" }), L.isFinished({ ...CANCELLED, claimable: "0" })], ["Cancelled", true]);
const DONE = { id: 1, total: "500", claimed: "500", claimable: "0", claimable_display: "0 LEZ" };
check("fully claimed: status line and row", [L.statusLine(DONE), L.rowState(DONE), L.isClosed(DONE), L.isFinished(DONE)], ["Fully claimed.", "Fully claimed", true, true]);
check("a live schedule has no status line", [L.statusLine({ total: "10", claimed: "1", claimable: "2", claimable_display: "2 LEZ" }), L.rowState({ total: "10", claimed: "1", claimable: "2", claimable_display: "2 LEZ" })], ["", "2 LEZ to claim"]);
check("confirm sheet: cancel (creator vs other cancel authority)", [
  L.confirmText("cancel", { id: 0, chain_id: 0, locked_display: "0.000347 LEZ", mine: { creator: true } }),
  L.confirmText("cancel", { id: 2, chain_id: 2, locked_display: "381,484 LEZ", creator: HEXID, mine: { creator: false, cancel_authority: true } }, NAMES)
], [
  "Cancel schedule 0? The locked amount 0.000347 LEZ goes back to you. This can't be undone.",
  "Cancel schedule 2? The locked amount 381,484 LEZ goes back to its creator, alice · " + L.short(L.base58Of(HEXID)) + ". This can't be undone."
]);
check("confirm sheet: irrevocable", /can't be undone/.test(L.confirmText("irrevocable", { id: 2, chain_id: 2 })), true);
check("scheduleTitle", L.scheduleTitle({ id: 3, chain_id: 3, kind: "cliff-linear", total_display: "1.5 LEZ" }), "Schedule 3 · cliff, then evenly · 1.5 LEZ");
check("clean and hostOf", [L.clean("a\u202eb\u0007c"), L.hostOf("https://lez.nameswallet.app/"), L.hostOf("http://127.0.0.1:3071")], ["abc", "lez.nameswallet.app", "127.0.0.1:3071"]);
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("no 'hex or base58' wording on the screen", /hex or base58/i.test(qml), false);
  check("no green for state: state is said in words, in ink", /look\.good|\.success\b|"green"/.test(qml), false);
  check("a closed schedule hides Still locked and Next", /key: "Still locked"; visible: !!root\.selected && !Logic\.isClosed/.test(qml) && /key: "Next"; visible: !!root\.selected && !Logic\.isClosed/.test(qml), true);
  check("the kit is used, Vest's own copies are gone", [/import "kit"/.test(qml), /component (Action|Field|Link|Toggle|Fact|Panel):/.test(qml)], [true, false]);
}

// ── Names Wallet ───────────────────────────────────────────────────────────────────
// The Names Wallet SDK 1.1.0 (adds proposePrivateCall for private_call_signer). Maintainer
// replaces these two files byte for byte with Names' copy and re-pins SHA-256 hashes.
check("the Names Wallet SDK is version 1.1.0 (SDK 1.1) and exposes proposePrivateCall", (() => {
  const seen = [];
  const w = SDK.create({
    call: (mod, method, args, cb) => { seen.push([mod, method, args]); cb(JSON.stringify({ success: true, value: { request: "r1", state: "pending" } })); return true; },
    later: () => {},
    open: () => { seen.push(["open"]); }
  });
  w.current = { module: "names", display_name: "Names", app: "names_ui", sdk_version: "1.1" };
  w.proposePrivateCall("Private/P", { signer: "Public/S" }, "Claim privately", {}, { open: false });
  return [SDK.VERSION, SDK.SDK_VERSION, seen];
})(), [
  "1.1.0",
  "1.1",
  [["names", "propose_private_call", ["Private/P", '{"signer":"Public/S"}', "Claim privately"]]]
]);
check("names replies through the SDK: value, busy, refusal, missing, unclear", [
  SDK.reply(JSON.stringify({ success: true, value: { connected: true }, error: null })).value.connected,
  SDK.reply(JSON.stringify({ success: false, busy: true, value: null, error: "The wallet is busy; still working." })).busy,
  SDK.reply({ success: false, value: null, error: "ask for access first" }).error,
  SDK.reply("Module not connected: names").missing,
  SDK.reply("").unclear], [true, true, "ask for access first", true, true]);
check("Vest's Names words delegate non-sent states to the SDK and override sent with short-hash waiting text", [
  L.requestLine({ state: "pending" }, "the claim") === SDK.requestLine({ state: "pending" }, "the claim"),
  L.requestLine({ state: "rejected" }, "the claim") === SDK.requestLine({ state: "rejected" }, "the claim"),
  L.requestLine({ state: "sent", tx: "c056f400000000000000000000000000000000000000000000000000000013f4" }, "the claim"),
], [
  true,
  true,
  "Sent · transaction c056f4…13f4 · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.",
]);
check("zone check", [L.zoneProblem({ zone: { channel: "0404" } }, "0404"), /Switch Names Wallet to Vest's network/.test(L.zoneProblem({ zone: { channel: "01" } }, "0404")), /Switch Names Wallet to lez-testnet/.test(L.zoneProblem({ zone: { channel: "01" } }, "0404", "lez-testnet")), L.zoneProblem({}, "0404")], ["", true, true, ""]);
check("request lines", [L.requestLine({ state: "pending" }, "the claim"), L.requestLine({ state: "rejected" }, "the claim"), L.requestLine({ state: "done" }), L.requestOpen({ state: "running" }), L.requestOpen({ state: "done" })],
  ["Waiting for you to approve the claim in Names Wallet.", "You declined the claim in Names Wallet. Nothing was sent.", "", true, false]);
check("namesAccounts joins balances and keeps missing balances unknown (null)", L.namesAccounts({ accounts: [{ account: "Public/A", account_kind: "public" }, { account: "Private/B", account_kind: "private" }] }, [{ account: "Public/A", balance: "12" }]),
  [{ account: "Public/A", account_kind: "public", balance: "12" }, { account: "Private/B", account_kind: "private", balance: null }]);
check("namesAccounts keeps a real zero as \"0\" and unread/null/empty as null",
  L.namesAccounts(
    { accounts: [{ account: "Public/Z", account_kind: "public" }, { account: "Public/N", account_kind: "public" }, { account: "Public/E", account_kind: "public" }, { account: "Public/M", account_kind: "public" }] },
    [{ account: "Public/Z", balance: "0" }, { account: "Public/N", balance: null }, { account: "Public/E", balance: "" }]
  ),
  [
    { account: "Public/Z", account_kind: "public", balance: "0" },
    { account: "Public/N", account_kind: "public", balance: null },
    { account: "Public/E", account_kind: "public", balance: null },
    { account: "Public/M", account_kind: "public", balance: null }
  ]);
check("namesAccounts with an empty balance list marks every account unknown",
  L.namesAccounts({ accounts: [{ account: "Public/A", account_kind: "public" }] }, []),
  [{ account: "Public/A", account_kind: "public", balance: null }]);
check("balanceText: known amount, real zero, reading, and failed after retries", [
  L.balanceText({ balance: "28431410", balance_display: "28,431,410 LEZ" }, false),
  L.balanceText({ balance: "0", balance_display: "0 LEZ" }, false),
  L.balanceText({ balance: "0", balance_display: "0 LEZ" }, true),
  L.balanceText({ balance: "1600675" }, false),
  L.balanceText({ balance: "1000000000" }, false, 9),
  L.balanceText({ balance: null, balance_display: "Reading…" }, false),
  L.balanceText({ balance: null, balance_display: "Reading…" }, true),
  L.balanceText({ balance: "", balance_display: "" }, false),
  L.balanceText({ balance: "  ", balance_display: "0 LEZ" }, false),
  L.balanceText(null, false),
  L.balanceText({}, true)
], [
  "28,431,410 LEZ",
  "0 LEZ",
  "0 LEZ",
  "1,600,675 LEZ",
  "1 LEZ",
  "Reading…",
  "Balance not read · Refresh",
  "Reading…",
  "Reading…",
  "Reading…",
  "Balance not read · Refresh"
]);
check("balancesKnown: true when every public account has a balance (including 0), false when any is null", [
  L.balancesKnown([{ account: "Public/A", account_kind: "public", balance: "0" }, { account: "Private/B", account_kind: "private", balance: null }]),
  L.balancesKnown([{ account: "Public/A", account_kind: "public", balance: "10" }, { account: "Public/B", account_kind: "public", balance: null }]),
  L.balancesKnown([{ account: "Public/A", account_kind: "public", balance: "" }]),
  L.balancesKnown([])
], [true, false, false, true]);
check("balanceRetryDelay: 3 s, 6 s, 12 s, then stop (at most 4 tries)", [
  L.balanceRetryDelay(0), L.balanceRetryDelay(1), L.balanceRetryDelay(2), L.balanceRetryDelay(3), L.balanceRetryDelay(4), L.balanceRetryDelay(5)
], [0, 3000, 6000, 12000, 0, 0]);
check("shortOfFunds: null balance can't check, real \"0\" catches shortfall", [
  L.shortOfFunds(null, "1000"),
  L.shortOfFunds("", "1000"),
  L.shortOfFunds("0", "1000").startsWith("This schedule needs")
], ["", "", true]);
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml shows balances via balanceText and retries with one Timer", [
    qml.includes("Logic.balanceText(modelData, root.balanceFailed, root.nativeDecimals)"),
    qml.includes("Timer { id: balanceRetryTimer; repeat: false;")
  ], [true, true]);
}

// ── Guides ────────────────────────────────────────────────────────────────────────
check("guide: receiving, five one-line steps, current marked", L.guideSteps("receive", 2).map(s => s.state), ["done", "done", "now", "later", "later"]);
check("guide: paying out, the steps", L.guideSteps("pay", 0).map(s => s.text), ["Connect Names Wallet", "Choose who, how much and the schedule", "Approve it in Names Wallet", "It reaches them by itself", "Cancel it, or make it permanent, later if you need to"]);
check("guide: every step says what to do", ["receive", "pay"].every(r => L.guideSteps(r, 0).every(x => typeof x.detail === "string" && x.detail.length > 20)), true);
check("payee: a name shows who and the address", L.payeeLine("alice", { ok: true, name: "alice", base58: "FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z" }).ok, true);
check("payee: an unknown name says so", L.payeeLine("nobdy", { ok: false, error: "unknown LNS name: nobdy" }).text.startsWith("No one holds the LNS name nobdy"), true);
check("payee: a name with no account says so", L.payeeLine("jefdiesel", { ok: false, error: "LNS name 'jefdiesel' publishes no account to pay" }).text.startsWith("Can't pay jefdiesel by name yet"), true);
check("payee: an address is shown back", L.payeeLine("x", { ok: true, base58: "FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z" }).text.startsWith("Pays the address"), true);
check("names write words", [L.writeWhat("create"), L.writeWhat("cancel:3"), L.writeWhat("signal:3:1"), L.writeWhat("x")], ["the new schedule", "the cancel", "the milestone", "the request"]);
check("hex accounts show as base58", [L.base58Of("11".repeat(32)), L.base58Of("00".repeat(31) + "01"), L.base58Of("Public/x")], ["29d2S7vB453rNYFdR5Ycwt7y9haRT5fwVwL9zTmBhfV2", "1".repeat(31) + "2", "Public/x"]);
check("names: an unreadable answer is unclear (a read is asked again; a proposal never)", SDK.reply("<html>").unclear, true);
const FOUND = { ok: true, name: "alice", display: "alice", account: "FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z", forwardedFrom: null, lapsed: false };
check("payee through Names: a name shows who and the address", [L.payeeFromNames("alice", FOUND).ok, L.payeeFromNames("alice", FOUND).text], [true, "Pays alice · FLBC4V…BE2Z"]);
check("payee through Names: a forward says where it points", L.payeeFromNames("old", { ...FOUND, forwardedFrom: "old" }).text, "Pays old (it points to alice) · FLBC4V…BE2Z");
check("payee through Names: unknown, no account, can't check", [
  L.payeeFromNames("nobdy", { ok: false, code: "not_registered", name: "nobdy" }).text.startsWith("No one holds the LNS name nobdy"),
  L.payeeFromNames("empty", { ok: false, code: "no_account", name: "empty" }).text.startsWith("Can't pay empty by name"),
  L.payeeFromNames("alice", { ok: false, code: "unavailable", error: "Names Wallet is busy." }).retry], [true, true, true]);
check("the schedule is made for the account Names found, only for what is still typed", [
  L.payeeAccount(L.payeeFromNames("alice", FOUND), "alice"), L.payeeAccount(L.payeeFromNames("alice", FOUND), "alicia"),
  L.payeeAccount({ ok: true, base58: FOUND.account, text: "x" }, "alice"), L.payeeAccount(null, "alice")],
  ["Public/" + FOUND.account, "", "", ""]);
check("lezText", [L.lezText("1600675"), L.lezText("0"), L.lezText("1111000000000", 9), L.lezText("107285968", 9)], ["1,600,675 LEZ", "0 LEZ", "1,111 LEZ", "0.107285968 LEZ"]);
check("shortOfFunds: enough, too little, milestones, unknown balance", [
  L.shortOfFunds("2000", "1111"), L.shortOfFunds("107", "1111").startsWith("This schedule needs 1,111 LEZ, and the paying account holds 107 LEZ"),
  L.shortOfFunds("107285968000", "1111000000000", null, 9).startsWith("This schedule needs 1,111 LEZ, and the paying account holds 107.285968 LEZ"),
  L.shortOfFunds("1000", "0", ["600", "600"]).startsWith("This schedule needs"), L.shortOfFunds(undefined, "5")], ["", true, true, true, ""]);
check("createSummary says the LNS name typed", [L.createSummary({ summary: "S", amount_display: "1 LEZ" }, "jefdiesel"), L.createSummary({ summary: "S" }, "76DoKtAcVM98avrHdPV7PiUgzCz5mAUJWJKdv5Tbj8ub")], ["Create a Vest schedule: 1 LEZ from this account, to jefdiesel", "S"]);
check("importing a name says to ask for the schedule code", L.importProblem("jefdiesel", "BawxwquWtPEVcrwSFftD6jS3XFxZNv4qYrV8pkyo9mu7 is not a schedule of this Vest program").startsWith("jefdiesel is a person's LNS name, not a schedule."), true);
{
  const rc = L.receiptOf({ id: 3, amountDisplay: "1 LEZ", kind: "linear", start: L.atLocal(2026, 10, 21, 9, 0), end: L.atLocal(2026, 10, 22, 9, 0), cancelable: true, transferable: false,
    fromAddr: "BawxwquWtPEVcrwSFftD6jS3XFxZNv4qYrV8pkyo9mu7", fromName: "jefdiesel", toAddr: "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk", toName: "jef04", tx: "ab".repeat(32), code: "cd".repeat(16) });
  check("receipt: title, names first, addresses kept, what to share", [rc.title, rc.rows[1].value, rc.rows[1].addr.length, rc.rows[2].value, rc.rows[3].value.startsWith("Evenly, from Sat 21 Nov 2026 · 09:00"), rc.share.startsWith("It shows up in their Vest by itself")],
    ["Schedule 3 created", "jefdiesel", 44, "jef04", true, true]);
}
check("guide: where a receiver is", [L.receiveStep({}), L.receiveStep({ connected: true }), L.receiveStep({ connected: true, schedules: true }), L.receiveStep({ connected: true, schedules: true, claimable: true }), L.receiveStep({ connected: true, schedules: true, approving: true })], [0, 1, 2, 3, 4]);
check("guide: where a payer is", [L.payStep({}), L.payStep({ connected: true }), L.payStep({ connected: true, justCreated: true }), L.payStep({ connected: true, manages: true })], [0, 1, 3, 4]);
check("each kind explained in one sentence", ["linear", "cliff-linear", "milestone"].map(k => L.kindExplain(k).split(". ").length <= 2 && L.kindExplain(k).length > 20), [true, true, true]);
check("timelines", [L.timeline("linear").length, L.timeline("cliff-linear")[1].kind, L.timeline("milestone").every(s => s.kind !== "unlocking")], [1, "cliff", true]);
check("what happens next", [L.nextLine("create", { id: 3 }), /address/.test(L.nextLine("import")) || /list/.test(L.nextLine("import")), L.nextLine("nothing")], ["Schedule 3 is live. It shows up in their Vest by itself. If it doesn't, send them its schedule code (Copy schedule code, below).", true, ""]);
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("the words: LEZ is the coin, Logos the network", [/on LEZ\b/.test(qml), /Pay tokens out over time, or claim what has unlocked for you\./.test(qml)], [false, true]);
  check("the wallet only through the SDK: no direct module calls to names", [/callModuleAsync\("names"/.test(qml), /NamesWallet \{ id: wallet; app: "vesting_ui"/.test(qml), /wallet\.(connect|proposeCall|proposePrivateCall|withdraw|resolve|check|disconnect|chooseWallet)\(/.test(qml)], [false, true, true]);
  check("names calls pass text only", [...qml.matchAll(/wallet\.\w+\(([^)]*)\)/g)].filter(m => /Number\(/.test(m[1])).map(m => m[0]), []);
  check("0.11.0: both signers offered (Names Wallet default + LEZ wallet folder), password never persisted in QML", [
    /What do you want to do\?/.test(qml) && /label: "Connect"/.test(qml),
    /Use a LEZ wallet folder/.test(qml),
    /Stop using this folder/.test(qml),
    /secret: true/.test(qml),
    /Qt\.labs\.settings|Settings\s*\{/.test(qml),
  ], [true, true, true, true, false]);
  check("0.11.0: wallet-folder writes use pre_claim_summary, wallet_send_start/status, claim_private_start/status and confirmation sheets (never blocking sends)", [
    qml.includes('call("pre_claim_summary"'),
    qml.includes('call("wallet_send_start"'),
    qml.includes('call("wallet_send_status"'),
    qml.includes('call("claim_private_start"'),
    qml.includes('call("claim_private_status"'),
    qml.includes('call("claim_public"'),
    qml.includes('call("claim_private"'),
    qml.includes('call("close_wallet"'),
  ], [true, true, true, true, true, false, false, true]);
  check("several wallets: Vest offers the choice", [/root\.namesState === "choose"/.test(qml), /wallet\.wallets/.test(qml)], [true, true]);
}

// ── QML hygiene (as basecamp/logic.test.mjs) ───────────────────────────────────────
const reserved = /\.(public|private|protected|package|interface|implements|static|let|yield|enum|class|const|export|import|extends|super)\b/;
for (const file of ["./qml/Main.qml", "./qml/logic.mjs", "./qml/NamesWalletSDK.mjs", "./qml/NamesWallet.qml", ...["Action", "BackButton", "FactRow", "Field", "Link", "Look", "PageHeader", "RunsOn", "TechDetails", "Tick"].map(k => `./qml/kit/${k}.qml`)]) {
  const source = readFileSync(new URL(file, import.meta.url), "utf8").split("\n");
  const dotted = source
    .map((line, i) => [i + 1, line.replace(/"(\\.|[^"\\])*"|'(\\.|[^'\\])*'|\/\/.*$/g, '""')])
    .filter(([, line]) => reserved.test(line))
    .map(([n]) => n);
  check(`no reserved word after a dot in ${file}`, dotted, []);
}

// ── Extra coverage: exports with no test, or only a one-line assertion ───────────────
// Amounts stay decimal strings; times are epoch ms. The BUG-marked checks below are meant to
// fail: they show a wrong result for an ordinary input. logic.mjs is not changed in this job.

// cmpDec, decSub and sumAmounts were only exercised indirectly through atLeast/above/vested.
check("cmpDec: order, leading zeros, null, u128 boundary", [
  L.cmpDec("0", "0"), L.cmpDec("2", "10"), L.cmpDec("10", "2"), L.cmpDec("0002", "2"),
  L.cmpDec(null, "0"), L.cmpDec(U128, String(BigInt(U128) - 1n))
], [0, -1, 1, 0, 0, 1]);
check("decSub: zeros, borrows, u128", [
  L.decSub("0", "0"), L.decSub("1000", "1"), L.decSub("000100", "99"), L.decSub(U128, "1")
], ["0", "999", "1", (BigInt(U128) - 1n).toString()]);
check("sumAmounts: empty, null, several, leading zeros, u128", [
  L.sumAmounts([]), L.sumAmounts([null]), L.sumAmounts(["1", "2", "3"]),
  L.sumAmounts(["0002", "7"]), L.sumAmounts([U128, "0"])
], ["0", "0", "6", "9", U128]);

// isNative and txText had only indirect coverage.
check("isNative: LEZ, zero account, a token id", [
  L.isNative(""), L.isNative(null), L.isNative(" lez "), L.isNative("0".repeat(64)),
  L.isNative(ID), L.isNative("LEZ ")
], [true, true, true, true, false, true]);

// isFullyClaimed and isClosed: empty, zero, partial, cancelled, fully claimed, u128.
check("isFullyClaimed: empty, zero, partial, exact, u128", [
  L.isFullyClaimed({}), L.isFullyClaimed({ total: "0", claimed: "0" }),
  L.isFullyClaimed({ total: "100", claimed: "99" }), L.isFullyClaimed({ total: "100", claimed: "000100" }),
  L.isFullyClaimed({ total: U128, claimed: U128 })
], [false, true, false, true, true]);
check("isClosed: cancelled, claimed out, still live", [
  L.isClosed({}), L.isClosed({ cancelled: true, total: "10", claimed: "0" }),
  L.isClosed({ total: "10", claimed: "10" }), L.isClosed({ total: "10", claimed: "9" })
], [false, true, true, false]);

// Vesting maths around a full claim and a cancellation that froze the vested amount.
check("a fully claimed schedule has nothing claimable or locked", [
  L.vested(DONE, NOW), L.claimable(DONE, NOW), L.locked(DONE, NOW)
], ["500", "0", "0"]);
check("a cancelled schedule keeps only its frozen amount claimable", [
  L.claimable({ ...LINEAR, cancelled: true, vestedAtCancel: "500000", claimed: "200000" }, LINEAR.end),
  L.locked({ ...LINEAR, cancelled: true, vestedAtCancel: "500000" }, LINEAR.end)
], ["300000", "500000"]);

// inText and dateText at the boundaries their headers promise.
check("inText: zero, seconds, minutes, a day and a half", [
  L.inText(-5, NOW), L.inText(1, NOW), L.inText(59999, NOW), L.inText(60000, NOW),
  L.inText(3600000 - 1, NOW), L.inText(DAY, NOW), L.inText(DAY + 12 * 3600000, NOW)
], ["now", "in 1 s", "in 1 min", "in 1 min", "in 1 h", "in 1 day", "in 1 day 12 h"]);
check("dateText: epoch and a normal date (local)", [L.dateText(new Date(1970, 0, 1, 12).getTime()), L.dateText(new Date(2026, 10, 20, 0, 0).getTime()), L.dateText(new Date(2026, 10, 20, 23, 59).getTime())], ["1970-01-01", "2026-11-20", "2026-11-20"]);
// Fixed (found by these tests):
check("dateText: an invalid date should be empty", [L.dateText("not a date"), L.dateText(undefined), L.dateText(null)], ["", "", ""]);
// Fixed (found by these tests):
check("inText: one millisecond under a day", L.inText(DAY - 1, NOW), "in 1 day");

// nextUnlock: the end boundary and a row with no dates.
check("nextUnlock: at the end there is nothing left", [
  L.nextUnlock(LINEAR, LINEAR.end).at, L.nextUnlock(LINEAR, LINEAR.end).text
], [0, "Fully unlocked — nothing left to unlock."]);
check("nextUnlock: a row with no dates", L.nextUnlock({}, NOW).text, "Fully unlocked — nothing left to unlock.");
// Fixed (found by these tests):
check("nextUnlock: fewer signals than tranches", [
  L.nextUnlock({ ...MILE, signalled: [] }, NOW).text,
  L.nextUnlock({ ...MILE, signalled: [true] }, NOW).text
], ["Next unlock: milestone 1 — when the creator says it's reached.", "Next unlock: milestone 2 — when the creator says it's reached."]);

// Fee coverage and payer names not reached by the existing feeCheck assertions.

// connectProblem: an unreachable RPC, an unknown reason, and a wallet not opened yet.

// clean and the payee/reply fallbacks that earlier checks did not reach.
check("clean: length, null, control and bidi characters", [
  L.clean("x".repeat(250)).length, L.clean(null), L.clean("a\u0000b\u202ec")
], [200, "", "abc"]);
check("payeeLine: a rate limit is retryable", (() => {
  const p = L.payeeLine("alice", { ok: false, error: "429 too many requests" });
  return [p.ok, p.retry, /Couldn't check alice/.test(p.text), /429/.test(p.text)];
})(), [false, true, true, true]);
check("payeeLine: an unrecognised refusal, and no reason at all", [
  L.payeeLine("bob", { ok: false, error: "nope" }).text,
  L.payeeLine("bob", { ok: false }).text
], ["That isn't an address or an LNS name Vest can find: nope", "That isn't an address or an LNS name Vest can find."]);

// requestLine: the states not in the earlier check.
check("requestLine: running, expired, cancelled, failed, nothing", [
  L.requestLine({ state: "running" }, "the claim"),
  L.requestLine({ state: "expired" }, "the claim"),
  L.requestLine({ state: "cancelled" }, "the claim"),
  L.requestLine({ state: "failed", error: "no fee" }, "the claim"),
  L.requestLine(null, "the claim"),
  L.requestOpen({ state: "pending" }), L.requestOpen(null)
], [
  "Names Wallet is sending the claim…",
  "Nobody approved the claim within 10 minutes, so Names Wallet dropped it. Nothing was sent.",
  "You withdrew the claim. Nothing was sent.",
  "Names Wallet couldn't send the claim: no fee.",
  "", true, false
]);

// Guides and result lines: boundaries and the remaining actions.
check("guideSteps: before the first and past the last step", [
  L.guideSteps("receive", -1).map(s => s.state), L.guideSteps("receive", 9).map(s => s.state)
], [Array(5).fill("later"), Array(5).fill("done")]);
check("guide steps: approving wins over a claim or a new schedule", [
  L.receiveStep({ connected: true, schedules: true, claimable: true, approving: true }),
  L.payStep({ connected: true, approving: true, justCreated: true, manages: true })
], [4, 2]);
check("nextLine: a claim to another of my accounts names it (round 9 T2)", L.nextLine("claim", { toLabel: "bob · 7nKjuS…6SSW" }), "The tokens are in bob · 7nKjuS…6SSW. Come back when more unlocks.");
check("nextLine: every remaining action", [
  L.nextLine("batch"), L.nextLine("claim", { next: "in 3 days" }), L.nextLine("cancel"),
  L.nextLine("irrevocable"), L.nextLine("signal"), L.nextLine("transfer"), L.nextLine("connect")
], [
  "The schedules are live. Send each person their schedule code, or your LNS name.",
  "The tokens are in your account. Come back when more unlocks (in 3 days).",
  "Nothing more unlocks. What had already unlocked stays theirs to claim.",
  "Nobody can cancel it any more; it runs to the end.",
  "They can claim that part now.",
  "The person receiving claims from now on; send them the schedule code.",
  "Vest now looks for schedules paying your accounts; they show up under Claimable and Unvested."
]);
check("writeWhat: the other write names", [L.writeWhat("irrevocable:3"), L.writeWhat("transfer:3")], ["making it permanent", "the transfer"]);
check("an unknown kind reads as linear in words and on the timeline", [
  L.kindExplain("x"), L.timeline("x")
], [L.kindExplain("linear"), L.timeline("linear")]);

// Accounts and amounts at the edges not covered above.
check("accountKind: empty, upper-case hex, a dotted name, a prefixed hex id", [
  L.accountKind(""), L.accountKind(null), L.accountKind(HEXID.toUpperCase()),
  L.accountKind("alice.name"), L.accountKind("Public/" + HEXID)
], ["", "", "hex", "name", ""]);
check("base58Of: empty and all-zero accounts", [L.base58Of(""), L.base58Of("0".repeat(64))], ["", "1".repeat(32)]);
check("fromModule: a null row", [L.fromModule(null).kind, L.fromModule(null).tranches], ["", []]);
const BIGAMT = "123456789012345678901234567890";
check("toBase: zero decimals, a large amount, spaces and commas", [
  L.toBase("0.5", 0), L.toBase(BIGAMT), L.toBase(" 1,000 "), L.toBase(" 1,000.5 ", 9)
], ["", BIGAMT, "1000", "1000500000000"]);

// The last one-line formatting helpers: empty input and the default token.
check("grouped, amountText and short: empty and boundary lengths", [
  L.grouped(null), L.grouped(""), L.grouped("1234567"),
  L.amountText("1000", ""), L.amountText("1000", "USDC"),
  L.short(null), L.short("12345678901234"), L.short("123456789012345")
], ["null", "", "1,234,567", "1,000 LEZ", "1,000 USDC", "null", "12345678901234", "123456…2345"]);
check("parseDate: empty and null are not a date", [
  Number.isNaN(L.parseDate("")), Number.isNaN(L.parseDate(null)), L.parseDate(" 2026-11-23 ")
], [true, true, Date.UTC(2026, 10, 23)]);
check("hostOf: no scheme, a port, nothing", [
  L.hostOf("lez.nameswallet.app"), L.hostOf("https://x:8080/a"), L.hostOf(null)
], ["lez.nameswallet.app", "x:8080", ""]);
check("resolvedLines: none and several", [
  L.resolvedLines([]), L.resolvedLines([{ name: "a", base58: "B" }, { name: "c", base58: "D" }])
], [[], ["a resolves to B.", "c resolves to D."]]);
check("zoneProblem: no zone or no chain to compare", [
  L.zoneProblem(null, "2da7"), L.zoneProblem({ zone: { channel: "2da7" } }, ""),
  L.zoneProblem({ zone: { channel: "2DA7" } }, "2da7")
], ["", "", ""]);


// QML's JavaScript engine (V4) has no BigInt: a BigInt literal makes the whole file fail to load in Basecamp.
{
  const src = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8").replace(/\/\/.*$/gm, "");
  check("logic.mjs has no BigInt literals (QML can't parse them)", /\b\d+n\b/.test(src), false);
}

// QML's engine reserves the old Java-style words: a variable named like these stops the whole file loading in Basecamp.
{
  const reservedNames = ["short", "int", "long", "byte", "char", "float", "double", "boolean", "native", "transient", "volatile", "synchronized", "throws", "goto", "abstract", "final"];
  for (const f of ["./qml/Main.qml", "./qml/logic.mjs", "./qml/NamesWalletSDK.mjs"]) {
    const src = readFileSync(new URL(f, import.meta.url), "utf8").replace(/\/\/.*$/gm, "").replace(/"(\\.|[^"\\])*"/g, '""');
    const bad = reservedNames.filter(w => new RegExp("\\b(var|let|const)\\s+" + w + "\\b").test(src));
    check("no reserved word used as a name in " + f, bad, []);
  }
}
// ── Local date-and-time picker (monthGrid, atLocal, partsOf, dateTimeText) ────────────
check("monthGrid: February 2027 starts on Monday with 28 real days", (() => {
  const g = L.monthGrid(2027, 1);
  return [g.length, g[0].day, g[0].inMonth, new Date(g[0].date).getDay(),
    g.filter((c) => c.inMonth).length, g[41].day, g[41].inMonth];
})(), [42, 1, true, 1, 28, 14, false]);
check("monthGrid: a 31-day month starting on Sunday (March 2026)", (() => {
  const g = L.monthGrid(2026, 2);
  return [g[0].day, g[0].inMonth, g[6].day, g[6].inMonth,
    g.filter((c) => c.inMonth).length, g[41].day, g[41].inMonth];
})(), [23, false, 1, true, 31, 5, false]);
check("monthGrid: days stay local midnight across a daylight-saving change", (() => {
  const g = L.monthGrid(2026, 2);
  const at = (day) => g.filter((c) => c.inMonth && c.day === day)[0];
  return [7, 8, 9].map((day) => {
    const d = new Date(at(day).date);
    return [L.partsOf(at(day).date).day, d.getHours(), d.getMinutes()];
  });
})(), [[7, 0, 0], [8, 0, 0], [9, 0, 0]]);
check("atLocal and partsOf round-trip a local moment", L.partsOf(L.atLocal(2026, 10, 21, 9, 5)),
  { year: 2026, month: 10, day: 21, hour: 9, minute: 5 });
{
  const text = L.dateTimeText(L.atLocal(2026, 10, 21, 9, 0));
  check("dateTimeText: a full moment and an empty field",
    [/^Sat 21 Nov 2026 · 09:00 \(your time(, .+)?\)$/.test(text), L.dateTimeText(-1), L.dateTimeText(null)],
    [true, "", ""]);
}

// QML's int is 32-bit: a time in milliseconds held in one wraps to 1970. Times must be real.
{
  const src = readFileSync(new URL("./qml/kit/DateTimeField.qml", import.meta.url), "utf8") + readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const bad = (src.match(/property int (ms|picked|today|[a-zA-Z]*(Ms|Time))\b/g) || []);
  check("no time in milliseconds is held in a 32-bit int property", bad, []);
}

// ── Schedules arrive by themselves: the left menu, Unvested, the scan lines ─────────────
{
  const me = { beneficiary: true, creator: false };
  const row = (extra) => ({ id: 1, kind: "linear", total: "1000", total_display: "1,000 LEZ", claimed: "0", claimable: "0", start: NOW + DAY, end: NOW + 10 * DAY, creator: "0a".repeat(32), mine: me, ...extra });
  const claimNow = row({ id: 2, claimable: "5", start: NOW - DAY });
  const later = row({ id: 3, chain_id: 3 });
  const done = row({ id: 4, claimed: "1000" });
  const cancelled = row({ id: 5, cancelled: true, claimed: "300" });
  const cancelledLeft = row({ id: 6, cancelled: true, claimable: "20" });
  const notMine = row({ id: 7, claimable: "9", mine: { beneficiary: false, creator: true } });
  const all = [claimNow, later, done, cancelled, cancelledLeft, notMine];
  check("category: claimable, unvested, closed (the module's incoming() words)",
    [claimNow, later, done, cancelled, cancelledLeft].map(L.receiveCategory), ["claimable", "unvested", "closed", "closed", "claimable"]);
  check("menu: Claimable and Unvested count the schedules paying you", L.menuItems(all).map(m => [m.key, m.label, m.count]),
    [["claimable", "Claimable", 2], ["unvested", "Unvested", 1], ["pay", "Paying out", -1], ["settings", "Settings", -1]]);
  check("paying(): only schedules paying you", L.paying(all, "claimable").map(s => s.id), [2, 6]);
  check("next claim: the module's next_unlock first", L.nextClaimAt(row({ next_unlock: NOW + 5 * DAY }), NOW), NOW + 5 * DAY);
  check("next claim: start, cliff, milestone", [L.nextClaimAt(later, NOW), L.nextClaimAt(row({ kind: "cliff-linear", start: NOW - DAY, cliff: NOW + 3 * DAY }), NOW), L.nextClaimAt(row({ kind: "milestone" }), NOW)], [NOW + DAY, NOW + 3 * DAY, 0]);
  check("until: a date", L.untilLine(later, NOW), "Nothing to claim until " + L.dateTimeText(NOW + DAY) + ".");
  check("until: a milestone has no date", L.untilLine(row({ kind: "milestone" }), NOW), "Nothing to claim until the creator says the next milestone is reached.");
  check("unvested row: from the LNS name", L.unvestedRow(later, { ["0a".repeat(32)]: "alice" }, NOW), { label: "Schedule 3 · 1,000 LEZ from alice", detail: "until " + L.dateText(NOW + DAY) });
  check("unvested row: from a short address without a name", /^Schedule 3 · 1,000 LEZ from \w{6}…\w{4}$/.test(L.unvestedRow(later, {}, NOW).label), true);
  check("scan line: Up to block N of M · K found while reading", L.scanLine({ to_block: 40000, tip: 45883, known: 12, pending: 4, done: false }), "Up to block 40,000 of 45,883 · 12 found, 4 still loading");
  check("scan line: quiet once at the tip, or before the first answer", [L.scanLine({ to_block: 45883, tip: 45883, done: true }), L.scanLine(null), L.scanLine({ done: false })], ["", "", "Looking for schedules on the chain…"]);
  const names = { ["0a".repeat(32)]: "alice", ["0b".repeat(32)]: "bob" };
  check("new line: one schedule", L.newLine([{ creator: "0a".repeat(32) }], names), "New: 1 schedule from alice");
  check("new line: several, names once each", L.newLine([{ creator: "0a".repeat(32) }, { creator: "0b".repeat(32) }, { creator: "0a".repeat(32) }], names), "New: 3 schedules from alice and bob");
  check("new line: nothing new says nothing", L.newLine([], names), "");
  check("guide and receipt no longer send people to a Receive tab",
    [L.guideSteps("pay", 0), L.guideSteps("receive", 0)].flat().concat([{ text: L.receiptOf({}).share, detail: L.nextLine("create", { id: 1 }) }]).some(x => /open Receive/.test(x.text + x.detail)), false);
  check("scanHasChanges: true on changed or non-empty found, false otherwise", [
    L.scanHasChanges({ changed: true, found: [] }),
    L.scanHasChanges({ changed: false, found: ["S1"] }),
    L.scanHasChanges({ changed: false, found: [] }),
    L.scanHasChanges({}),
    L.scanHasChanges(null)
  ], [true, true, false, false, false]);
  {
    const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
    check("Main.qml starts first discover when chainOpen becomes true, not before", [
      qml.includes("onChainOpenChanged:"),
      qml.includes("if (!chainOpen || (activeSigner === \"names\" && !accountsSent) || scanStarted) return"),
      qml.includes('if (!scanStarted && namesState === "connected")')
    ], [true, true, false]);
    check("Main.qml refreshes list when discover reports changed, found, or an unloaded complete disk scan",
      qml.includes("if (Logic.scanNeedsListReload(r, schedules.length, hasSigner, listLoadedOnce)) scanFoundUnread = true"), true);
    check("Main.qml stops scanTimer, resets scan state, clears module accounts, and drops stale discover replies on disconnect", [
      qml.includes("running: root.chainOpen && root.scanStarted && root.scanDone && !root.scanBusy && root.scanFailures === 0"),
      qml.includes('call("set_accounts", ["[]"], function() {})'),
      qml.includes("if (!chainOpen || gen !== scanGen)"),
      qml.includes("if (!connected) { scanTimer.restart(); return }")
    ], [true, true, true, false]);
    check("Main.qml hides scanning line during scanProblem and clears scan state in saveNetwork", [
      qml.includes('visible: root.chainOpen && root.scanText !== "" && root.scanProblem === ""'),
      /function saveNetwork\(\)[\s\S]{0,1500}resetScan\(\)/.test(qml)
    ], [true, true]);
  }
}

// ── Deep-review fixes (0.6.3; see .ref/VERIFIED.md) ──────────────────────────────────
{
  // #2: a private account can't hold a schedule role: it could never sign the claim or the change.
  const P = "Private/" + ID, U = "Public/" + ID;
  check("validateCreate: a private beneficiary or authority is refused", [
    L.validateCreate(valid("linear", { beneficiary: P })).ok,
    /private account/.test(L.validateCreate(valid("linear", { beneficiary: P })).errors[0]),
    L.validateCreate(valid("linear", { cancelAuthority: P })).ok,
    L.validateCreate(valid("milestone", { tranches: ["1"], milestoneAuthority: P })).ok,
    L.validateCreate(valid("linear", { beneficiary: U, cancelAuthority: U })).ok
  ], [false, true, false, false, true]);
  check("problemRole: private refused, public/name/hex fine, bad text keeps its own words", [
    L.problemRole(P) !== "", L.problemRole(U), L.problemRole("alice"), L.problemRole("ab".repeat(32)), L.problemRole("")
  ], [true, "", "", "", "Enter an address or an LNS name."]);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml: a transfer to a private account is refused before Names Wallet is asked",
    /function doTransfer[\s\S]{0,400}Logic\.problemRole\(typed\.account\)[\s\S]{0,200}namesWrite\("transfer"/.test(qml), true);

  // #3: a decimal comma is refused, never read as ten times the amount.
  check("toBase: commas only as thousands separators", [
    L.toBase("1,5"), L.toBase("0,5"), L.toBase("1,00"), L.toBase("1,2345"), L.toBase(",5"), L.toBase("1.5,0"),
    L.toBase("1,000"), L.toBase("12,345,678"), L.toBase("12,345,678.25", 9), L.toBase("1,000.5", 9)
  ], ["", "", "", "", "", "", "1000", "12345678", "12345678250000000", "1000500000000"]);

  // #10: the zone shown is the one at the date shown, not today's.
  const summer = { getTimezoneOffset: () => 240 }, winter = { getTimezoneOffset: () => 300 };
  check("timeZoneName: the offset of the date given", [L.timeZoneName(summer), L.timeZoneName(winter), L.timeZoneName({ getTimezoneOffset: () => 0 })], ["UTC−4", "UTC−5", "UTC"]);
  const src = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");
  check("dateTimeText names the zone of its own date", /var zone = timeZoneName\(d\)/.test(src), true);
  const inMay = L.dateTimeText(Date.UTC(2027, 4, 22, 13, 0)), offMay = -new Date(Date.UTC(2027, 4, 22, 13, 0)).getTimezoneOffset();
  check("dateTimeText: the zone matches the moment's own offset", inMay.includes(L.timeZoneName(new Date(Date.UTC(2027, 4, 22, 13, 0)))) && (offMay === 0 ? /UTC\)$/.test(inMay) : true), true);

  // #16: of the two payout-box lookups, a found account wins; a failure waits for the other.
  const found = { ok: true, base58: ID, text: "Pays alice" };
  const noOwner = { ok: false, text: "Can't pay alice by name yet" };
  const busy = { ok: false, retry: true, text: "Couldn't check alice just now" };
  check("payeePick: found wins at once, a failure waits while the other is out", [
    L.payeePick(found, true, null), L.payeePick(noOwner, true, null), L.payeePick(busy, true, null)
  ], [found, null, null]);
  check("payeePick: the last answer decides; a definite failure beats a busy one", [
    L.payeePick(found, false, noOwner), L.payeePick(busy, false, noOwner), L.payeePick(noOwner, false, busy), L.payeePick(busy, false, null)
  ], [found, noOwner, noOwner, busy]);
  check("Main.qml: checkPayee merges both lookups through payeePick (a busy module never hides Names' answer)", [
    /Logic\.payeePick\(v, out > 0, earlier\)/.test(qml),
    /if \(!v\.retry\) settle\(v\)/.test(qml)
  ], [true, false]);

  // #15: the receipt's "Receives" address is what was found, else the module's lookup of the name.
  check("receiptTo: payee found, else the module's resolved name, else the address sent", [
    L.receiptTo({ ok: true, via: "names", account: "AcctNames" }, "Public/AcctNames", "alice", []),
    L.receiptTo(null, "alice", "alice", [{ name: "alice", base58: "AcctVest" }]),
    L.receiptTo({ ok: false, checking: true }, "Alice", "Alice", [{ name: "alice", base58: "AcctVest" }]),
    L.receiptTo(null, "Public/" + ID, "Public/" + ID, []),
    L.receiptTo(null, "ab".repeat(32), "ab".repeat(32), [{ name: "bob", base58: "Other" }]) === L.base58Of("ab".repeat(32))
  ], ["AcctNames", "AcctVest", "AcctVest", ID, true]);
  check("Main.qml: the create receipt uses what was sent, not the form after approval", [
    /var creatorId = payer \? payer\.id : cCreator/.test(qml), /var sentPayee = root\.payee/.test(qml),
    /Logic\.receiptTo\(sentPayee, p\.beneficiary, typed, built\.resolved\)/.test(qml),
    /var payerAcct = findById\(publicAccounts, cCreator\)/.test(qml)
  ], [true, true, true, false]);

  // #14: "Paid from" follows the accounts Names Wallet gives now.
  check("Main.qml: a stale Paid-from account is replaced, and cleared on disconnect", [
    // 0.9.2: the account kept across a re-share (creatorWanted) first, else the first one given.
    /if \(!findById\(publicAccounts, cCreator\)\)\s*cCreator = creatorWanted !== "" && findById\(publicAccounts, creatorWanted\) \? creatorWanted : \(publicAccounts\.length \? publicAccounts\[0\]\.id : ""\)/.test(qml),
    /function onDisconnected\(\)[\s\S]{0,600}cCreator = ""/.test(qml)
  ], [true, true]);

  // #13: the creator may make a schedule permanent too (core::make_irrevocable allows both).
  check("Main.qml: Make it permanent shows for the cancel authority or the creator",
    qml.includes("visible: managed.modelData.cancelable && (managed.modelData.mine.cancel_authority || managed.modelData.mine.creator)"), true);

  // #6: Done keeps hours and minutes typed without Return.
  const dtf = readFileSync(new URL("./qml/kit/DateTimeField.qml", import.meta.url), "utf8");
  check("DateTimeField: Done commits the typed hour and minute first",
    /function done\(\) \{[\s\S]{0,160}setHour\(hourInput\.text\)[\s\S]{0,40}setMinute\(minuteInput\.text\)[\s\S]{0,40}field\.ms = Logic\.atLocal/.test(dtf), true);

  // Finding #3: zone_id and sequencer verification when channel matches or chain_id is blank.
  const ch = "04".repeat(32), z1 = "52".repeat(32), z2 = "aa".repeat(32);
  check("zoneProblem checks zone_id and sequencer fallback", [
    L.zoneProblem({ zone: { channel: ch, zone_id: z1 } }, ch, "lez-testnet", z1, "https://testnet.lez.logos.co"),
    /Switch Names Wallet to lez-testnet/.test(L.zoneProblem({ zone: { channel: ch, zone_id: z2 } }, ch, "lez-testnet", z1, "https://testnet.lez.logos.co")),
    /Switch Names Wallet to lez-testnet/.test(L.zoneProblem({ zone: { channel: ch }, sequencer: "https://other.example/" }, ch, "lez-testnet", z1, "https://testnet.lez.logos.co")),
    L.zoneProblem({ zone: { channel: ch }, sequencer: "https://testnet.lez.logos.co/" }, ch, "lez-testnet", z1, "https://testnet.lez.logos.co"),
    /Switch Names Wallet to custom/.test(L.zoneProblem({ zone: {}, sequencer: "https://other.example" }, "", "custom", z1, "https://rpc.example")),
    L.zoneProblem({ zone: { channel: ch } }, ch, "lez-testnet", z1, "https://testnet.lez.logos.co")
  ], ["", true, true, "", true, ""]);
  check("Main.qml checks zoneMismatch against zone_id and rpc", [
    qml.includes("Logic.zoneProblem(wallet.config, info.network.chain_id, root.networkName, info.network.zone_id, info.network.rpc)"),
    qml.includes("if (w.state !== \"connected\" || root.zoneMismatch)")
  ], [true, true]);

  // Finding #5 + V7(c): Settings and Back are reachable when disconnected, on another zone, or missing wallet.
  check("Main.qml exposes Settings and Back when the menu is hidden and on error/otherZone cards", [
    qml.includes('visible: !root.menuShown && root.tab !== "settings"; text: "Settings"; onPressed: root.tab = "settings"'),
    qml.includes('visible: !root.menuShown && root.tab === "settings"; text: "Back"; onPressed: root.tab = "claimable"'),
    qml.includes('text: "Network settings"; onPressed: root.tab = "settings"')
  ], [true, true, true]);

  // Finding #6 + Job D: schedule code copy uses scheduleShareCode (base58 + token id for token schedules) consistently.
  check("Main.qml copies schedule share codes consistently", [
    qml.includes('root.copy(Logic.scheduleShareCode(root.selected.address, root.selected.token), "code:" + root.selected.id)'),
    qml.includes('root.copy(Logic.scheduleShareCode(managed.modelData.address, managed.modelData.token), "managedCode:" + managed.modelData.id)')
  ], [true, true]);

  // Finding #14: labelled strips Public/ and resolves hex names; createSummary includes beneficiary_base58.
  const b58Hex = L.base58Of(HEXID);
  check("labelled strips Public/ prefix and resolves LNS names from hex map", [
    L.labelled("Public/" + b58Hex, NAMES),
    L.labelled("Public/" + ID, {}),
    L.labelled("Public/" + ID, {}).startsWith("Public…")
  ], ["alice · " + L.short(b58Hex), L.short(ID), false]);
  check("createSummary includes shortened beneficiary_base58 when present",
    L.createSummary({ summary: "S", amount_display: "1 LEZ", beneficiary_base58: "76DoKtAcVM98avrHdPV7PiUgzCz5mAUJWJKdv5Tbj8ub" }, "jefdiesel"),
    "Create a Vest schedule: 1 LEZ from this account, to jefdiesel (76DoKt…j8ub)");
  check("Main.qml passes caller_hex || caller to Logic.labelled",
    qml.includes("Logic.labelled(r.caller_hex || r.caller, root.names)"), true);
}

// ── 0.7.2 UX fixes (V1–V13) ──────────────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const dtf = readFileSync(new URL("./qml/kit/DateTimeField.qml", import.meta.url), "utf8");

  // V1: connectProblem maps Names' no-wallet refusal to plain guidance.
  const NAMES_NO_WALLET = "The Names wallet has no wallet on LEZ 0.4.1 yet; the person creates it in the Names app first, then the app asks again.";
  check("connectProblem: exact Names no-wallet message and fallback", [
    L.connectProblem(NAMES_NO_WALLET),
    L.connectProblem("Wallet has no wallet yet"),
    L.connectProblem("Names Wallet is busy."),
    L.connectProblem(null)
  ], [
    { noWallet: true, text: "Names Wallet has no wallet yet. Open Names Wallet, create your wallet there (Create my wallet), then come back and press Connect again." },
    { noWallet: true, text: "Names Wallet has no wallet yet. Open Names Wallet, create your wallet there (Create my wallet), then come back and press Connect again." },
    { noWallet: false, text: "Names Wallet is busy." },
    { noWallet: false, text: "" }
  ]);

  // V3: dateTimeShort for compact date-picker boxes.
  check("dateTimeShort: compact local moment and empty inputs", [
    L.dateTimeShort(L.atLocal(2026, 11, 6, 9, 0)),
    L.dateTimeShort(L.atLocal(2026, 0, 21, 14, 5)),
    L.dateTimeShort(-1),
    L.dateTimeShort(null),
    L.dateTimeShort(undefined),
    L.dateTimeShort("")
  ], ["6 Dec 2026, 09:00", "21 Jan 2026, 14:05", "", "", "", ""]);
  check("DateTimeField uses Logic.dateTimeShort", dtf.includes("Logic.dateTimeShort(field.ms)"), true);

  // V5 + N2: amountProblem explains whole-LEZ amount errors (and supports explicit decimals).
  check("amountProblem: whole LEZ (default 0 decimals) and explicit decimals", [
    L.amountProblem("1000", "Amount"),
    L.amountProblem("1,000", "Amount"),
    L.amountProblem("0.5", "Amount"),
    L.amountProblem("1,000.5", "Amount"),
    L.amountProblem("1,5", "Amount"),
    L.amountProblem("0", "Amount"),
    L.amountProblem("0.0", "Milestone 1"),
    L.amountProblem("", "Amount"),
    L.amountProblem("  ", "Milestone 2"),
    L.amountProblem("abc", "Amount"),
    L.amountProblem("-1", "Amount"),
    L.amountProblem("0.5", "Amount", 9),
    L.amountProblem("1,5", "Amount", 9),
    L.amountProblem("0.0000000001", "Amount", 9)
  ], [
    "",
    "",
    "Amount: LEZ comes in whole numbers (1000, not 0.5).",
    "Amount: LEZ comes in whole numbers (1000, not 0.5).",
    "Amount: LEZ comes in whole numbers (1000, not 0.5).",
    "Amount must be more than 0 LEZ.",
    "Milestone 1 must be more than 0 LEZ.",
    "Amount: enter how much LEZ.",
    "Milestone 2: enter how much LEZ.",
    "Amount: enter a whole number of LEZ, for example 1000.",
    "Amount: enter a whole number of LEZ, for example 1000.",
    "",
    "Amount: use a dot for decimals (1.5, not 1,5).",
    "Amount: LEZ has at most 9 decimals."
  ]);
  check("validateCreate amount messages say more than 0 LEZ", [
    L.validateCreate(valid("linear", { amount: "0" })).errors[0],
    L.validateCreate(valid("milestone", { tranches: ["0"] })).errors[0]
  ], ["Amount must be more than 0 LEZ.", "Milestone 1 must be more than 0 LEZ."]);

  // V6 (updated for M4 + P10): receive guide step 4 covers both public and private claims honestly.
  const step4 = L.guideSteps("receive", 0)[3];
  check("receive guide step 4 covers public and private claims with honest proving times", [
    step4.text,
    /about 5 to 10 minutes on a recent Mac/i.test(step4.detail),
    /public for now/i.test(step4.detail)
  ], ["Claim to your public or private account", true, false]);

  // V7: walletDisplayName avoids 'Names (names)'; menu stays hidden before connecting.
  check("walletDisplayName: Names Wallet vs other wallet vs null", [
    L.walletDisplayName({ module: "names", display_name: "Names" }),
    L.walletDisplayName({ module: "xwallet", display_name: "X Wallet" }),
    L.walletDisplayName(null)
  ], ["Names Wallet", "X Wallet", ""]);
  check("Main.qml shows menu once chain is readable or a signer is active", qml.includes("readonly property bool menuShown: chainOpen || hasSigner\n"), true);

  // V8: scanProblemLine strips repeated retry wording and doubled punctuation.
  check("scanProblemLine: strips repeated 'Try again in a minute' and trailing punctuation", [
    L.scanProblemLine("The network answered with an error. Try again in a minute."),
    L.scanProblemLine("The network is busy (rate limited); try again in a minute"),
    L.scanProblemLine("")
  ], [
    "Couldn't look for schedules on the chain just now: The network answered with an error. Vest tries again by itself in a minute; you can still pay out and claim meanwhile.",
    "Couldn't look for schedules on the chain just now: The network is busy (rate limited). Vest tries again by itself in a minute; you can still pay out and claim meanwhile.",
    "Couldn't look for schedules on the chain just now. Vest tries again by itself in a minute; you can still pay out and claim meanwhile."
  ]);

  // V10 + V13: render.py marker intact, milestone total does not pass map index as decimals, vest.* objectNames set.
  check("Main.qml keeps render.py marker and passes single arg to Logic.toBase in milestone total", [
    qml.includes("Item {\n    id: root\n"),
    qml.includes("cTranches.map(Logic.toBase)")
  ], [true, false]);
  check("Main.qml sets vest.* objectNames on key controls", [
    "vest.root", "vest.roleReceive", "vest.rolePay", "vest.kindLinear", "vest.kindCliff", "vest.kindMilestone",
    "vest.connectButton", "vest.openNamesButton", "vest.settingsLink", "vest.settingsBackLink", "vest.guideLink",
    "vest.hideStepsButton", "vest.beneficiaryField", "vest.amountField", "vest.startField", "vest.cliffField",
    "vest.endField", "vest.cancelAuthField", "vest.milestoneAuthField", "vest.createButton", "vest.saveNetworkButton",
    "vest.resultLine", "vest.nextLine"
  ].every(name => qml.includes('"' + name + '"')), true);
}

// ── Private claims in Basecamp (RFP-017 M4) ──────────────────────────────────────────
{
  const pubAcct = { id: HEXID, base58: ID, private: false };
  const privAcct = { id: "0b".repeat(32), base58: "P".repeat(34), private: true };
  check("privateAccounts and privateAccountId", [
    L.privateAccounts([pubAcct, privAcct]).length,
    L.privateAccounts([{ account: "Private/X", account_kind: "private" }]).length,
    L.privateAccountId(privAcct),
    L.privateAccountId({ account: "Private/X" })
  ], [1, 1, "Private/" + "P".repeat(34), "Private/X"]);

  check("privateClaimReady requires feature private_call_signer and a shared private account", [
    L.privateClaimReady(["private_call_signer"], [pubAcct, privAcct]),
    L.privateClaimReady(["private_call_signer"], [pubAcct]),
    L.privateClaimReady(["call_reads_clock"], [pubAcct, privAcct]),
    L.privateClaimReady([], [])
  ], [true, false, false, false]);

  check("privateProofMinutes: unified 5 to 10 minutes on a recent Mac for LEZ and token", [
    L.privateProofMinutes(false),
    L.privateProofMinutes(true),
    L.PRIVATE_PROOF_TIME
  ], ["5 to 10", "5 to 10", "about 5 to 10 minutes on a recent Mac"]);

  check("privateFeeText: pending, covered, short, reverts, refused", [
    L.privateFeeText(null).fee,
    L.privateFeeText({ fee_about_display: "0.005 LEZ", fee_at_most_display: "0.006 LEZ", reserve_display: "0.006 LEZ", available_display: "0.01 LEZ", covered: true }),
    L.privateFeeText({ fee_about_display: "0.005 LEZ", fee_at_most_display: "0.006 LEZ", covered: false, short_by: "2000000", action: "Add at least 0.002 LEZ to alice, then Check claim again." }),
    L.privateFeeText({ fee_about_display: "0.005 LEZ", covered: false, reverts: true, revert_reason: "nothing claimable", action: "The network would refuse this claim: nothing claimable. Nothing was sent." }),
    L.privateFeeText({ fee_about_display: "0.025 LEZ", covered: false, refused: true, refusal: "over_max_fee" }).ok
  ], [
    "Working out the fee…",
    { fee: "About 0.005 LEZ (at most 0.006 LEZ)", status: "Fee check: ok (holds 0.01 LEZ; reserves 0.006 LEZ)", ok: true, action: "" },
    { fee: "About 0.005 LEZ (at most 0.006 LEZ)", status: "Add at least 0.002 LEZ to alice, then Check claim again.", ok: false, action: "Add at least 0.002 LEZ to alice, then Check claim again." },
    { fee: "About 0.005 LEZ", status: "The network would refuse this claim: nothing claimable. Nothing was sent.", ok: false, action: "The network would refuse this claim: nothing claimable. Nothing was sent." },
    false
  ]);

  check("privateRefusalText covers every refusal code", [
    /doesn't hold enough LEZ/i.test(L.privateRefusalText("fee_short")),
    /network would refuse/i.test(L.privateRefusalText("reverts")),
    /safety limit/i.test(L.privateRefusalText("over_max_fee")),
    /more than the fee/i.test(L.privateRefusalText("signer_debit")),
    /refused this claim/i.test(L.privateRefusalText("other"))
  ], [true, true, true, true, true]);

  const T0 = 1_700_000_000_000;
  check("privatePhaseLine: check states, needs_prover, running phases, elapsed minutes, LEZ vs token", [
    L.privatePhaseLine({ state: "pending", check: "running" }, T0, false),
    L.privatePhaseLine({ state: "pending", check: "needs_prover" }, T0, false),
    L.privatePhaseLine({ state: "pending", check: "ready" }, T0, false),
    L.privatePhaseLine({ state: "running", phase: "plan" }, T0, false),
    L.privatePhaseLine({ state: "running", phase: "simulate" }, T0, false),
    L.privatePhaseLine({ state: "running", phase: "prove", prove_started: T0 }, T0 + 30_000, false),
    L.privatePhaseLine({ state: "running", phase: "prove", prove_started: T0 }, T0 + 3 * 60_000, false),
    L.privatePhaseLine({ state: "running", phase: "prove", prove_started: T0 }, T0 + 4 * 60_000, true),
    L.privatePhaseLine({ state: "running", phase: "submit" }, T0, false),
    L.privatePhaseLine({ state: "running", phase: "confirm" }, T0, false),
    L.privatePhaseLine({ state: "rejected" }, T0, false)
  ], [
    "Names Wallet is working out the fee…",
    "Names Wallet needs a one-time download to prove private claims on this computer; approve it in Names Wallet.",
    "Approve it in Names Wallet.",
    "Checking again…",
    "Checking again…",
    "Names Wallet is proving the claim on this computer: less than 1 min so far, usually about 5 to 10 minutes on a recent Mac. You can keep using Basecamp.",
    "Names Wallet is proving the claim on this computer: 3 min so far, usually about 5 to 10 minutes on a recent Mac. You can keep using Basecamp.",
    "Names Wallet is proving the claim on this computer: 4 min so far, usually about 5 to 10 minutes on a recent Mac. You can keep using Basecamp.",
    "Sent · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.",
    "Sent · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.",
    "You declined the private claim in Names Wallet. Nothing was sent."
  ]);

  check("privateCanWithdraw: pending and pre-submit running only", [
    L.privateCanWithdraw({ state: "pending" }),
    L.privateCanWithdraw({ state: "running", phase: "plan" }),
    L.privateCanWithdraw({ state: "running", phase: "prove" }),
    L.privateCanWithdraw({ state: "running", phase: "submit" }),
    L.privateCanWithdraw({ state: "running", phase: "confirm" }),
    L.privateCanWithdraw({ state: "done" })
  ], [true, true, true, false, false, false]);

  check("nextLine for private claim names the private account",
    L.nextLine("claim", { isPrivate: true, next: "in 3 days" }),
    "The tokens are in your private account. Come back when more unlocks (in 3 days).");

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml uses wallet.proposePrivateCall with open: false and removes the old can't-yet sentence", [
    /wallet\.proposePrivateCall\([^\n]*\{\s*open:\s*false\s*\}\)/.test(qml),
    /which it can't yet/.test(qml),
    qml.includes('"vest.privacyDisclosure"'),
    qml.includes('"vest.openNamesForProverButton"'),
    qml.includes('"vest.sharePrivateButton"')
  ], [true, false, true, true, true]);
}

// ── 0.8.1 fixes (N1–N9) ──────────────────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const factRow = readFileSync(new URL("./qml/kit/FactRow.qml", import.meta.url), "utf8");

  // N1(e): refresh clears scanProblem and retries discoverOnce when chainOpen and idle.
  check("Main.qml refresh() clears scanProblem and retries discoverOnce()",
    /function refresh\(\)[\s\S]{0,1200}if \(chainOpen && !scanBusy\)\s*\{\s*scanProblem = ""\s*discoverOnce\(\)\s*\}/.test(qml), true);

  // N2 + single zero-amount wording: DECIMALS = 0, Main.qml reads native_decimals and uses "Amount".
  check("N2: DECIMALS is 0 and Main.qml reads info.network.native_decimals and uses Amount wording", [
    L.DECIMALS,
    qml.includes("info.network.native_decimals"),
    qml.includes('Logic.amountProblem(amountField.text, "Amount", root.nativeDecimals)'),
    qml.includes('"How much"')
  ], [0, true, true, true]); // "How much" remains only as the field Label, never in amountProblem

  // N3 + guide link wrapping at 390 wide.
  check("N3: narrow 390px layout uses GridLayout in Choice/ImportRow/FactRow and wraps vest.guideLink", [
    /component Choice:[\s\S]{0,1100}GridLayout \{/.test(qml),
    /component ImportRow: GridLayout \{/.test(qml),
    /objectName: "vest\.guideLink"[\s\S]{0,400}wrapMode: Text\.Wrap/.test(qml),
    /objectName: "vest\.guideLink"[\s\S]{0,400}Math\.min\(implicitWidth, parent\.width\)/.test(qml),
    /visible: line\.width >= 360/.test(qml),
    /summary: column\.width >= 420 \?/.test(qml),
    factRow.includes("GridLayout {") && factRow.includes("columns: fact.wide ? 2 : 1")
  ], [true, true, true, true, true, true, true]);

  // N4: scoped result blocks and tab/selection clearing.
  check("N4: claim, manage, import and transfer ResultLines exist and onTabChanged clears results", [
    qml.includes('"vest.claimResult"'),
    qml.includes('"vest.manageResult"'),
    qml.includes('"vest.importResult"'),
    qml.includes('"vest.transferResult"'),
    qml.includes("autoTabSwitching = true"),
    qml.includes("onRecipientIdChanged:")
  ], [true, true, true, true, true, true]);

  // N5: milestone authority wording and Unlock milestones button.
  const myMile = {
    kind: "milestone",
    creator: "01".repeat(32),
    milestone_authority: "02".repeat(32),
    tranches: ["100", "200"],
    signalled: [true, false],
    mine: { beneficiary: true, creator: false, milestone_authority: true }
  };
  const creatorAuthMile = {
    kind: "milestone",
    creator: "01".repeat(32),
    milestone_authority: "01".repeat(32),
    tranches: ["100", "200"],
    signalled: [false, false],
    mine: { beneficiary: true, creator: true, milestone_authority: false }
  };
  const otherAuthMile = {
    kind: "milestone",
    creator: "01".repeat(32),
    milestone_authority: "09".repeat(32),
    tranches: ["100", "200"],
    signalled: [false, false],
    mine: { beneficiary: true, creator: true, milestone_authority: false }
  };
  check("N5: milestone authority gets self-actionable wording in untilLine and nextUnlock", [
    L.untilLine(myMile, NOW),
    L.nextUnlock(myMile, NOW).text,
    L.untilLine(creatorAuthMile, NOW),
    L.nextUnlock(creatorAuthMile, NOW).text,
    L.untilLine(otherAuthMile, NOW),
    L.nextUnlock(otherAuthMile, NOW).text,
    L.untilLine(MILE, NOW, true),
    qml.includes('"vest.unlockMilestonesButton"')
  ], [
    "You say when milestone 2 is reached: press Unlock milestones below.",
    "You say when milestone 2 is reached: press Unlock milestones below.",
    "You say when milestone 1 is reached: press Unlock milestones below.",
    "You say when milestone 1 is reached: press Unlock milestones below.",
    "Nothing to claim until the creator says the next milestone is reached.",
    "Next unlock: milestone 1 — when the creator says it's reached.",
    "You say when milestone 3 is reached: press Unlock milestones below.",
    true
  ]);

  // N6: sendFailedLine gives next step for "the wallet couldn't send it" and falls back to requestLine.
  const hiddenFail = { state: "failed", error: "the wallet couldn't send it" };
  check("N6: sendFailedLine and sendFailedInNames explain Names Wallet hidden failures", [
    L.sendFailedInNames(hiddenFail),
    L.sendFailedInNames({ state: "failed", error: "the wallet couldn't send it." }),
    L.sendFailedInNames({ state: "failed", error: "no fee" }),
    L.sendFailedInNames({ state: "rejected" }),
    L.sendFailedLine(hiddenFail, "the new schedule"),
    L.sendFailedLine({ state: "failed", error: "no fee" }, "the claim"),
    L.sendFailedLine({ state: "rejected" }, "the claim"),
    qml.includes("Logic.sendFailedLine("),
    qml.includes('"vest.resultOpenNamesButton"')
  ], [
    true,
    true,
    false,
    false,
    "Names Wallet couldn't send the new schedule. It says why in Names Wallet (its notice and its Activity page).",
    "Names Wallet couldn't send the claim: no fee.",
    "You declined the claim in Names Wallet. Nothing was sent.",
    true,
    true
  ]);

  // N8 + N9: Open Names Wallet immediate feedback and vest.newBannerHide objectName.
  check("N8 + N9: openingNames feedback timer and vest.newBannerHide objectName", [
    qml.includes("property bool openingNames: false"),
    qml.includes('busyLabel: "Opening Names Wallet…"'),
    qml.includes("interval: 8000; repeat: false"),
    qml.includes('"vest.newBannerHide"')
  ], [true, true, true, true]);
}

// ── 0.8.2 fixes (Job 5: P1–P4, P9–P17, P19) ─────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const actionQml = readFileSync(new URL("./qml/kit/Action.qml", import.meta.url), "utf8");
  const techQml = readFileSync(new URL("./qml/kit/TechDetails.qml", import.meta.url), "utf8");
  const tx = "c6d0f1abcdef0123456789abcdef0123456789abcdef0123456789abcdef3e3a";

  // P1: sent-waiting-for-block is progress, never red, and refreshes until landed.
  const sentReq = { state: "sent", tx };
  const sentUnconfirmed = { state: "failed", submitted: true, confirmed: false, tx };
  const sentErrorText = { state: "failed", error: "sent, waiting for its block", tx };
  const realFail = { state: "failed", error: "nonce mismatch" };
  check("P1: isSentWaiting, isSendFailure, sentWaitingLine and sendFailedLine handle sent-waiting states", [
    L.isSentWaiting(sentReq),
    L.isSentWaiting(sentUnconfirmed),
    L.isSentWaiting(sentErrorText),
    L.isSentWaiting(realFail),
    L.isSendFailure(sentReq),
    L.isSendFailure(sentErrorText),
    L.isSendFailure(realFail),
    L.sendFailedInNames(sentErrorText),
    L.requestTx({ tx_hash: tx }),
    L.sendFailedLine(sentReq, "the claim"),
    L.sendFailedLine({ state: "sent" }, "the claim"),
    L.privatePhaseLine(sentReq, NOW, true)
  ], [
    true, true, true, false,
    false, false, true, false,
    tx,
    "Sent · transaction c6d0f1…3e3a · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.",
    "Sent · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.",
    "Sent · transaction c6d0f1…3e3a · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking."
  ]);
  check("P1: Main.qml handles isSentWaiting as progress and polls with pendingPollTimer", [
    qml.includes("Logic.isSentWaiting(v)"),
    qml.includes("Logic.isSendFailure(v)"),
    qml.includes("Timer { id: pendingPollTimer; interval: 5000; repeat: false;"),
    qml.includes("Logic.scheduleActionLanded(")
  ], [true, true, true, true]);

  // P2 + P11: confirmText names the creator when cancel authority != creator, and explains linear drift.
  check("P2 + P11: confirmText and vestsOverTime", [
    L.vestsOverTime({ kind: "linear", locked: "100", cancelled: false }),
    L.vestsOverTime({ kind: "cliff-linear", locked: "100", cancelled: false }),
    L.vestsOverTime({ kind: "linear", locked: "0", cancelled: false }),
    L.vestsOverTime({ kind: "linear", locked: "100", cancelled: true }),
    L.vestsOverTime({ kind: "milestone", locked: "100", cancelled: false }),
    L.confirmText("cancel", { id: 2, chain_id: 2, kind: "linear", locked: "381484", locked_display: "381,484 LEZ", creator: HEXID, mine: { creator: false, cancel_authority: true } }, NAMES),
    L.confirmText("cancel", { id: 2, chain_id: 2, kind: "milestone", locked: "100", locked_display: "100 LEZ", creator: HEXID, mine: { creator: true } }, NAMES)
  ], [
    true, true, false, false, false,
    "Cancel schedule 2? The locked amount 381,484 LEZ (as of now; what has vested grows every minute, so the refund can be slightly smaller when it lands) goes back to its creator, alice · " + L.short(L.base58Of(HEXID)) + ". This can't be undone.",
    "Cancel schedule 2? The locked amount 100 LEZ goes back to you. This can't be undone."
  ]);
  const beginClaimBlock = qml.slice(qml.indexOf("function beginClaim()"), qml.indexOf("function beginPrivateClaim("));
  const beginPrivateBlock = qml.slice(qml.indexOf("function beginPrivateClaim("), qml.indexOf("function openPrivateClaim()"));
  const askGraveBlock = qml.slice(qml.indexOf("function askGrave("), qml.indexOf("function doGrave()"));
  check("P11: Main.qml shows claim drift note and refreshes chain on Check claim and Cancel", [
    qml.includes('"vest.claimDriftNote"'),
    askGraveBlock.includes("readChain()"),  // vt2 item 6: before Make it permanent too
    beginClaimBlock.includes("readChain()"),
    beginPrivateBlock.includes("readChain()")
  ], [true, true, true, true]);

  // P3: Cancel / Make permanent confirm renders inline in managed-row delegate, not at top of page.
  check("P3: confirm Sheet is inline in managed-row delegate and passes root.names", [
    qml.includes('visible: root.sheet !== null && String(root.sheet.schedule.id) === String(managed.modelData.id)'),
    qml.includes('Logic.confirmText(root.sheet.kind, root.sheet.schedule, root.names)'),
    qml.includes('visible: root.tab === "pay" && root.sheet !== null')
  ], [true, true, false]);

  // P4: scheduleSnapshot / scheduleActionLanded and per-schedule resultFor scoping.
  const baseSched = { id: 4, claimed: "100", cancelled: false, cancelable: true, beneficiary: "aa".repeat(32), signalled: [true, false] };
  const snap = L.scheduleSnapshot(baseSched);
  check("P4: scheduleActionLanded detects claim, cancel, irrevocable, signal, transfer, and rejects unchanged or other id", [
    L.scheduleActionLanded(snap, baseSched, "claim"),
    L.scheduleActionLanded(snap, { ...baseSched, id: 5, claimed: "200" }, "claim"),
    L.scheduleActionLanded(snap, { ...baseSched, claimed: "200" }, "claim"),
    L.scheduleActionLanded(snap, { ...baseSched, cancelled: true }, "cancel"),
    L.scheduleActionLanded(snap, { ...baseSched, cancelable: false }, "irrevocable"),
    L.scheduleActionLanded(snap, { ...baseSched, signalled: [true, true] }, "signal"),
    L.scheduleActionLanded(snap, { ...baseSched, beneficiary: "bb".repeat(32) }, "transfer")
  ], [false, false, true, true, true, true, true]);
  check("P4: Main.qml scopes results by resultFor and clears stale failedAction on refresh", [
    qml.includes('property string resultFor: ""'),
    qml.includes('String(managed.modelData.id) === root.resultFor'),
    qml.includes('String(root.selected.id) === root.resultFor'),
    qml.includes('if (resultBad && failedAction !== null)')
  ], [true, true, true, true]);

  // P9: Action.qml caps width to parent and elides; Claim privately label shortened.
  check("P9: kit/Action.qml caps width to parent and elides, and private claim label fits 390px", [
    actionQml.includes("Math.min(actionText.implicitWidth + 28, parent.width)"),
    actionQml.includes("elide: Text.ElideRight"),
    qml.includes('? "Claim privately" : "Claim in Names Wallet"'),
    qml.includes('"Claim privately in Names Wallet"')
  ], [true, true, true, false]);

  // P12: Cancel, permanent, unlock, transfer append tx hash; ResultLines has Copy link; TechDetails shows Last transaction.
  const doGraveBlock = qml.slice(qml.indexOf("function doGrave()"), qml.indexOf("function doSignal("));
  const doSignalBlock = qml.slice(qml.indexOf("function doSignal("), qml.indexOf("// ── Screen"));
  check("P12: Main.qml appends tx hashes and offers full-hash Copy link and Technical details row", [
    doGraveBlock.includes("Logic.requestTx(v)") && doGraveBlock.includes("· transaction "),
    doSignalBlock.includes("Logic.requestTx(v)") && doSignalBlock.includes("· transaction "),
    qml.includes('"vest.resultCopyTxLink"'),
    qml.includes("root.copySilent(root.resultTx)"),
    qml.includes('key: "Last transaction"')
  ], [true, true, true, true, true]);

  // P13: Narrow 390px cut-offs fixed (TechDetails summary hidden narrow, shortened hints, wrapping Timeline caption).
  const timelineBlock = qml.slice(qml.indexOf("component Timeline:"), qml.indexOf("component ImportRow:"));
  check("P13: TechDetails hides summary when narrow, placeholders shortened, Timeline caption wraps", [
    techQml.includes("visible: !tech.open && tech.summary !== \"\" && tech.width >= 420"),
    qml.includes('hint: "Who receives it: address or LNS name"'),
    qml.includes('hint: "Schedule code (the person paying you has it)"'),
    qml.includes('hint: "Their address or LNS name"'),
    qml.includes('hint: "e.g. 500"'),
    timelineBlock.includes("wrapMode: Text.Wrap"),
    timelineBlock.includes("elide: Text.ElideRight")
  ], [true, false, false, false, true, true, false]);

  // P14: hasLockedMilestone hides Unlock milestones button once all milestones are unlocked.
  check("P14: hasLockedMilestone and Main.qml button visibility", [
    L.hasLockedMilestone({ kind: "milestone", tranches: ["100", "200"], signalled: [true, false] }),
    L.hasLockedMilestone({ kind: "milestone", tranches: ["100", "200"], signalled: [true, true] }),
    L.hasLockedMilestone({ kind: "milestone", tranches: ["100", "200"], signalled: [] }),
    L.hasLockedMilestone({ kind: "linear", total: "100" }),
    qml.includes("Logic.hasLockedMilestone(root.selected)")
  ], [true, false, true, false, true]);

  // P15: pastStartWarning flags start < now and doCreate clears payee/amount/tranches on success.
  const doCreateBlock = qml.slice(qml.indexOf("function doCreate()"), qml.indexOf("function askGrave("));
  check("P15: pastStartWarning and validateCreate warnings", [
    L.pastStartWarning("linear", NOW - 60000, NOW),
    L.pastStartWarning("linear", NOW + 60000, NOW),
    L.pastStartWarning("milestone", NOW - 60000, NOW),
    L.validateCreate(valid("linear", { start: NOW - 60000 }), NOW).warnings.length,
    L.validateCreate(valid("linear", { start: NOW + 60000 }), NOW).warnings.length,
    qml.includes('"vest.pastStartWarning"'),
    doCreateBlock.includes('beneficiaryField.text = ""') && doCreateBlock.includes('amountField.text = ""')
  ], ["That start date is in the past: the part already unlocked can be claimed at once.", "", "", 1, 0, true, true]);

  // P16: Milestone decimal and invalid errors include Milestone N label.
  check("P16: amountProblem prefixes milestone errors with Milestone N", [
    L.amountProblem("0.5", "Milestone 2"),
    L.amountProblem("1,5", "Milestone 3"),
    L.amountProblem("abc", "Milestone 2")
  ], [
    "Milestone 2: LEZ comes in whole numbers (1000, not 0.5).",
    "Milestone 3: LEZ comes in whole numbers (1000, not 0.5).",
    "Milestone 2: enter a whole number of LEZ, for example 1000."
  ]);

  // P17: Don't claim sets a plain result line under claim (via Logic.cancelClaimResultLine).
  const cancelClaimBlock = qml.slice(qml.indexOf("function cancelClaim()"), qml.indexOf("function withdrawClaim()"));
  check("P17: cancelClaim sets resultAt, resultFor and plain withdrawn/not-sent message", [
    cancelClaimBlock.includes('resultAt = "claim"'),
    cancelClaimBlock.includes("resultFor = scheduleId"),
    cancelClaimBlock.includes("Logic.cancelClaimResultLine(")
      && L.cancelClaimResultLine({ hadRequest: true }) === "Nothing was sent. The request in Names Wallet was withdrawn."
  ], [true, true, true]);

  // P19: fromModule uses token_name for tokenLabel when present (base58 short id fallback).
  check("P19: fromModule uses token_name when supplied and falls back to short token id", [
    L.fromModule({ token: HEXID, token_name: "VESTTEST", kind: { type: "linear", start: 0, end: 10 } }).tokenLabel,
    L.fromModule({ token: HEXID, kind: { type: "linear", start: 0, end: 10 } }).tokenLabel,
    L.fromModule({ token: "0".repeat(64), token_name: "IGNORED", kind: { type: "linear", start: 0, end: 10 } }).tokenLabel
  ], ["VESTTEST", L.short(L.base58Of(HEXID)), "LEZ"]);
}

// ── Token selection and claim-fee sponsorship in Pay form (RFP-017 M4) ──────────────
{
  const HEX1 = "01".repeat(32);
  const HEX2 = "02".repeat(32);
  const DEF1 = "07".repeat(32);
  const DEF1_B58 = L.base58Of(DEF1);
  const DEF2 = "08".repeat(32);
  const DEF2_B58 = L.base58Of(DEF2);
  const H1 = {
    account: HEX1,
    account_base58: L.base58Of(HEX1),
    definition: DEF1_B58,
    definition_hex: DEF1,
    name: "Acme",
    balance: "5000",
    balance_display: "5,000 Acme"
  };
  const H2 = {
    account: HEX2,
    account_base58: L.base58Of(HEX2),
    definition: DEF2_B58,
    definition_hex: DEF2,
    name: null,
    balance: "100",
    balance_display: "100 base units"
  };

  check("holdingsForAccount and findHolding match hex or base58 accounts and definitions", [
    L.holdingsForAccount([H1, H2], HEX1),
    L.holdingsForAccount([H1, H2], "Public/" + L.base58Of(HEX1)),
    L.holdingsForAccount([H1, H2], ""),
    L.findHolding([H1], DEF1_B58),
    L.findHolding([H1], DEF1),
    L.findHolding([H1], "09".repeat(32))
  ], [[H1], [H1], [], H1, H1, null]);

  check("token labels never spoof LEZ", [
    L.tokenNameOf(H1),
    L.tokenNameOf(H2),
    L.tokenNameOf({ name: "LEZ" }),
    L.tokenNameOf({ name: "MyToken", symbol: "MTK" }),
    L.holdingLabel(H1),
    L.holdingLabel(H2),
    L.tokenUnitLabel(H1, DEF1_B58),
    L.tokenUnitLabel(null, DEF1_B58),
    L.tokenAmountText("1000000", "Acme"),
    L.tokenAmountText("1000000", "LEZ"),
    L.tokenAmountText("1000000", ""),
    L.tokenDetailText({ token: DEF1, token_base58: DEF1_B58, token_name: "Acme" }),
    L.tokenDetailText({ token: DEF1, token_name: null })
  ], [
    "Acme",
    "",
    "",
    "MTK",
    "Acme · " + L.short(DEF1_B58),
    "Token · " + L.short(DEF2_B58),
    "base units of Acme",
    "base units",
    "1,000,000 Acme",
    "1,000,000 base units",
    "1,000,000 base units",
    "Acme · " + L.short(DEF1_B58),
    L.short(DEF1_B58)
  ]);

  check("tokenAddressProblem and customTokenStatus", [
    L.tokenAddressProblem(DEF1_B58),
    L.tokenAddressProblem(DEF1),
    L.tokenAddressProblem(""),
    L.tokenAddressProblem("LEZ"),
    L.tokenAddressProblem("00".repeat(32)),
    L.tokenAddressProblem("Public/" + DEF1_B58),
    L.tokenAddressProblem("alice"),
    L.customTokenStatus(DEF1_B58, [H1], true),
    L.customTokenStatus("09".repeat(32), [H1], true),
    L.customTokenStatus("09".repeat(32), [], false)
  ], [
    "",
    "",
    "Enter the token's definition address.",
    "That is LEZ, not another token's definition address. Choose LEZ above.",
    "That is LEZ, not another token's definition address. Choose LEZ above.",
    "Enter the token's definition address without a Public/ or Private/ prefix.",
    "Enter a valid token definition address.",
    "Paying account holds 5,000 Acme.",
    "This paying account doesn't show a holding of that token yet. Vest checks again before sending.",
    "Token definition address looks valid."
  ]);

  check("tokenAmountProblem and shortOfTokenFunds use token units, never LEZ", [
    L.tokenAmountProblem("1000", "Amount", "Acme"),
    L.tokenAmountProblem("1,000", "Amount", "Acme"),
    L.tokenAmountProblem("0.5", "Amount", "Acme"),
    L.tokenAmountProblem("0", "Amount", "Acme"),
    L.tokenAmountProblem("", "Amount", "Acme"),
    L.tokenAmountProblem("abc", "Amount", ""),
    L.shortOfTokenFunds("5000", "5000", null, "Acme"),
    L.shortOfTokenFunds("5000", "6000", null, "Acme"),
    L.shortOfTokenFunds("5000", "0", ["3000", "3000"], "base units"),
    L.shortOfTokenFunds(null, "6000", null, "Acme")
  ], [
    "",
    "",
    "Token amounts come in whole units: 1000, not 0.5.",
    "Amount must be more than 0 Acme.",
    "Amount: enter how many Acme.",
    "Enter a whole number of base units, for example 1000.",
    "",
    "This schedule needs 6,000 Acme, and the paying account holds 5,000 Acme. Lower the amount, or add more Acme to the account first.",
    "This schedule needs 6,000 base units, and the paying account holds 5,000 base units. Lower the amount, or add more base units to the account first.",
    ""
  ]);

  check("sponsorHint, sponsorProblem and shortOfSponsorFunds", [
    L.sponsorHint(0),
    L.sponsorProblem("12000000", "6000000", 0),
    L.sponsorProblem("", "6000000", 0),
    L.sponsorProblem("12000000", "", 0),
    L.sponsorProblem("5000000", "6000000", 0),
    L.shortOfSponsorFunds("20000000", "12000000", 0),
    L.shortOfSponsorFunds("0", "12000000", 0),
    L.shortOfSponsorFunds(null, "12000000", 0)
  ], [
    "A private token claim costs about 5,967,500 LEZ on testnet. Size the deposit for how many claims you want to cover; anything unused comes back to you when the schedule ends.",
    "",
    "Float deposit: enter how much LEZ.",
    "Per-claim amount: enter how much LEZ.",
    "Per-claim amount (6,000,000 LEZ) can't be more than the float deposit (5,000,000 LEZ).",
    "",
    "Sponsoring claim fees needs 12,000,000 LEZ, and the paying account holds 0 LEZ. Lower the float deposit, or add LEZ to the paying account first.",
    ""
  ]);

  const spRow = L.toCreateRow({
    kind: "linear",
    beneficiary: "alice",
    token: DEF1_B58,
    amount: "1000",
    start: NOW,
    end: NOW + DAY,
    cancelable: true,
    transferable: false,
    sponsorDeposit: "12000000",
    sponsorPerClaim: "6000000"
  }, HEX1);
  check("toCreateRow includes sponsor fields for token schedules and validates sponsor options", [
    spRow.token,
    spRow.sponsor_deposit,
    spRow.sponsor_per_claim,
    L.validateCreate(valid("linear", { token: DEF1_B58, sponsorDeposit: "12000000", sponsorPerClaim: "6000000" })).ok,
    L.validateCreate(valid("linear", { token: "LEZ", sponsorDeposit: "12000000", sponsorPerClaim: "6000000" })).ok,
    L.validateCreate(valid("linear", { token: DEF1_B58, sponsorDeposit: "5000000", sponsorPerClaim: "6000000" })).ok,
    L.validateCreate(valid("linear", { token: DEF1_B58, amount: "0" })).errors[0]
  ], [DEF1_B58, "12000000", "6000000", true, false, false, "Amount must be more than 0."]);

  check("createSummary and receiptOf include token and claim fee float details", (() => {
    const sum = L.createSummary({
      summary: "S",
      amount_display: "1,000 Acme",
      beneficiary_base58: ID,
      sponsor_deposit_display: "12,000,000 LEZ"
    }, "alice");
    const rc = L.receiptOf({
      id: 4,
      amountDisplay: "1,000 Acme",
      tokenAddr: DEF1_B58,
      tokenName: "Acme",
      sponsorDepositDisplay: "12,000,000 LEZ",
      sponsorPerClaimDisplay: "6,000,000 LEZ",
      kind: "linear",
      start: NOW,
      end: NOW + DAY,
      cancelable: true,
      transferable: false,
      fromAddr: L.base58Of(HEX1),
      fromName: "bob",
      toAddr: ID,
      toName: "alice",
      tx: "ab".repeat(32),
      code: "cd".repeat(16)
    });
    return [sum, rc.rows[1], rc.rows[2]];
  })(), [
    "Create a Vest schedule: 1,000 Acme from this account, to alice (" + L.short(ID) + "), plus 12,000,000 LEZ fee float",
    { key: "Token", value: "Acme · " + DEF1_B58, addr: DEF1_B58, fullShown: true },
    { key: "Claim fee float", value: "12,000,000 LEZ (6,000,000 LEZ per private claim)" }
  ]);

  const tokNamed = L.fromModule({
    id: 7,
    chain_id: 7,
    kind: { type: "linear", start: NOW + DAY, end: NOW + 10 * DAY },
    token: DEF1,
    token_base58: DEF1_B58,
    token_name: "Acme",
    total: "1000",
    total_display: "1,000 Acme",
    claimed: "0",
    claimable: "0",
    creator: HEX1,
    mine: { beneficiary: true }
  });
  const tokUnnamed = L.fromModule({
    id: 8,
    chain_id: 8,
    kind: { type: "linear", start: NOW + DAY, end: NOW + 10 * DAY },
    token: DEF1,
    token_base58: DEF1_B58,
    token_name: null,
    total: "1000",
    total_display: "1,000 base units",
    claimed: "0",
    claimable: "0",
    creator: HEX1,
    mine: { beneficiary: true }
  });
  check("lists and detail label token schedules with the token, never LEZ", [
    tokNamed.tokenLabel,
    tokUnnamed.tokenLabel,
    L.scheduleTitle(tokNamed),
    L.scheduleTitle(tokUnnamed),
    L.unvestedRow(tokNamed, { [HEX1]: "alice" }, NOW).label,
    L.unvestedRow(tokUnnamed, { [HEX1]: "alice" }, NOW).label,
    L.rowState(tokNamed),
    L.rowState(tokUnnamed)
  ], [
    "Acme",
    L.short(DEF1_B58),
    "Schedule 7 · evenly · 1,000 Acme",
    "Schedule 8 · evenly · 1,000 base units (" + L.short(DEF1_B58) + ")",
    "Schedule 7 · 1,000 Acme from alice",
    "Schedule 8 · 1,000 base units (" + L.short(DEF1_B58) + ") from alice",
    "0 base units of Acme to claim",
    "0 base units to claim"
  ]);

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("Main.qml offers token selection and sponsorship with vest.* objectNames", [
    qml.includes('call("token_holdings"'),
    qml.includes("Pay the beneficiary's claim fees from a float you deposit"),
    /schedules of other tokens, aren't offered/.test(qml),
    [
      "vest.assetLez", "vest.assetHolding-", "vest.assetCustom",
      "vest.tokenHoldingsStatus", "vest.refreshTokensButton",
      "vest.customTokenField", "vest.customTokenHint",
      "vest.sponsorTick", "vest.sponsorHint",
      "vest.sponsorDepositField", "vest.sponsorPerClaimField",
      "vest.detailToken"
    ].every(name => qml.includes('"' + name + '"'))
  ], [true, true, false, true]);
}

// ── 0.8.4 fixes (Round 4: fee_reserve, P10, P15, N3–N8) ──────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const techQml = readFileSync(new URL("./qml/kit/TechDetails.qml", import.meta.url), "utf8");
  const wantFeeReserve = "The paying account can't cover the network fee Names Wallet holds while it sends. Add LEZ to it and try again.";

  // Shared: fee_reserve reason code from Names Wallet.
  check("fee_reserve: isFeeReserveFailure, isSendFailure, and sendFailedLine", [
    L.isFeeReserveFailure({ state: "failed", reason: "fee_reserve", error: "the wallet couldn't send it" }),
    L.isFeeReserveFailure({ state: "failed", reason_code: "fee_reserve" }),
    L.isFeeReserveFailure({ state: "failed", code: "fee_reserve" }),
    L.isFeeReserveFailure({ state: "rejected", reason: "fee_reserve" }),
    L.isFeeReserveFailure({ state: "failed", error: "fee_reserve" }),
    L.isFeeReserveFailure({ state: "sent", reason: "fee_reserve" }),
    L.isFeeReserveFailure({ state: "failed", error: "the wallet couldn't send it" }),
    L.isSendFailure({ state: "rejected", reason: "fee_reserve" }),
    L.sendFailedLine({ state: "failed", error: "the wallet couldn't send it", reason: "fee_reserve" }, "the new schedule"),
    L.sendFailedLine({ state: "failed", code: "fee_reserve" }, "the cancel"),
    L.sendFailedLine({ state: "failed", error: "the wallet couldn't send it" }, "the cancel")
  ], [
    true, true, true, true, true, false, false, true,
    wantFeeReserve,
    wantFeeReserve,
    "Names Wallet couldn't send the cancel. It says why in Names Wallet (its notice and its Activity page)."
  ]);
  check("fee_reserve: Main.qml wires isFeeReserveFailure in send failure branches",
    qml.includes("Logic.sendFailedInNames(v) || Logic.isFeeReserveFailure(v)"), true);

  // P15: doCreate resets startField.ms, cliffField.ms and endField.ms on success.
  const doCreateBlock = qml.slice(qml.indexOf("function doCreate()"), qml.indexOf("function askGrave("));
  check("P15: doCreate resets startField, cliffField and endField to -1 on success", [
    doCreateBlock.includes("startField.ms = -1"),
    doCreateBlock.includes("cliffField.ms = -1"),
    doCreateBlock.includes("endField.ms = -1")
  ], [true, true, true]);

  // N3: privateFeeNotes explains fixed proof cost, public cost, remaining balance, and small-claim warning.
  const smallLezNotes = L.privateFeeNotes(
    { fee_about: "5559904", available: "7567612", covered: true },
    { isToken: false, claimAmount: "178276", payer: HEXID, names: NAMES, decimals: 0 }
  );
  const largeLezNotes = L.privateFeeNotes(
    { fee_about: "5820200", available: "7567612", covered: true },
    { isToken: false, claimAmount: "10000000", payer: HEXID, names: NAMES, decimals: 0 }
  );
  const tokNotes = L.privateFeeNotes(
    { fee_about: "5967500", available: "7567612", covered: true },
    { isToken: true, claimAmount: "100", payer: HEXID, names: NAMES, decimals: 0 }
  );
  const shortNotes = L.privateFeeNotes(
    { fee_about: "5559904", available: "2000000", covered: false },
    { isToken: false, claimAmount: "178276", payer: HEXID, names: NAMES, decimals: 0 }
  );
  const revNotes = L.privateFeeNotes(
    { fee_about: "5559904", reverts: true },
    { isToken: false, claimAmount: "178276", decimals: 0 }
  );
  check("N3: privateFeeNotes for small LEZ, large LEZ, token, short, and reverting claims", [
    smallLezNotes,
    largeLezNotes.leaves,
    largeLezNotes.smaller,
    tokNotes.explain,
    tokNotes.leaves,
    tokNotes.smaller,
    shortNotes.leaves,
    shortNotes.smaller,
    revNotes
  ], [
    {
      explain: "A private claim costs about this much whatever the amount: it pays for the proof. Claiming publicly costs about 500,000 LEZ.",
      leaves: "Leaves about 2,007,708 LEZ in alice · " + L.short(L.base58Of(HEXID)) + ".",
      smaller: ""
    },
    "Leaves about 1,747,412 LEZ in alice · " + L.short(L.base58Of(HEXID)) + ".",
    "",
    "A private claim costs about this much whatever the amount: it pays for the proof.",
    "Leaves about 1,600,112 LEZ in alice · " + L.short(L.base58Of(HEXID)) + ".",
    "",
    "",
    "",
    { explain: "", leaves: "", smaller: "" }
  ]);
  // Public claiming is recommended only when its own fee (about 500,000) is under the claim.
  const smallerFor = (claimAmount, fee) => L.privateFeeNotes({ fee_about: fee || "5559904", available: "7567612", covered: true },
    { isToken: false, claimAmount, decimals: 0 }).smaller;
  check("N3: the private sheet recommends a public claim only when that costs less than the claim", [
    smallerFor("161"), smallerFor("500000"), smallerFor("500001"), smallerFor("5559903"), smallerFor("5559904"), smallerFor("450000", "460000"),
  ], ["", "", "For a claim this small, claiming publicly is cheaper.", "For a claim this small, claiming publicly is cheaper.", "", ""]);
  check("N3: Main.qml renders privateFeeNotes under Network fee", [
    qml.includes('"vest.privateFeeLeaves"'),
    qml.includes('"vest.privateFeeExplain"'),
    qml.includes('"vest.privateFeeCheaperPublic"'),
    qml.includes("Logic.privateFeeNotes(")
  ], [true, true, true, true]);

  // N4: privateBusyLabel reflects submit and confirm phases instead of staying on Proving in Names….
  check("N4: privateBusyLabel maps plan/prove vs submit vs confirm/sent", [
    L.privateBusyLabel({ state: "pending" }),
    L.privateBusyLabel({ state: "running", phase: "plan" }),
    L.privateBusyLabel({ state: "running", phase: "simulate" }),
    L.privateBusyLabel({ state: "running", phase: "prove" }),
    L.privateBusyLabel({ state: "running", phase: "submit" }),
    L.privateBusyLabel({ state: "running", phase: "confirm" }),
    L.privateBusyLabel({ state: "sent" }),
    qml.includes("Logic.privateBusyLabel(root.claimRequest)")
  ], [
    "Working…",
    "Proving in Names…",
    "Proving in Names…",
    "Proving in Names…",
    "Sending…",
    "Sent",
    "Sent",
    true
  ]);

  // N5: Switching schedule kind or editing create inputs clears a bad create error.
  check("N5: Main.qml clears bad create error on kind change and create field edits", [
    /function clearCreateError\(\)\s*\{\s*if \(resultAt === "create" && resultBad\) say\(""\)\s*\}/.test(qml),
    qml.includes("onCKindChanged: { clearCreateError(); clearCreateResult() }"),
    /id: beneficiaryField;[^\n]*\n\s*onTextChanged: \{[^\n]*root\.clearCreateError\(\)/.test(qml),
    /id: amountField;[^\n]*onTextChanged: root\.clearCreateError\(\)/.test(qml)
  ], [true, true, true, true]);

  // N6: TechDetails title fills width when summary is hidden so open/narrow headers stay left-aligned.
  check("N6: TechDetails.qml gives title Layout.fillWidth: !summaryText.visible", [
    techQml.includes("id: summaryText"),
    techQml.includes("Layout.fillWidth: !summaryText.visible")
  ], [true, true]);

  // N7: Create receipt Sheet renders directly after the create Card's ResultLines, not above the form.
  check("N7: receiptCard sits after vest.createResult and scrolls into view on receipt change", [
    qml.indexOf("id: receiptCard") > qml.indexOf('objectName: "vest.createResult"'),
    qml.includes("onReceiptChanged:")
  ], [true, true]);

  // N8: Short schedule code alongside local number in titles/rows/confirm, and code instead of number in nextLine & createSummary.
  const SADDR = "VuETD21111111111111111111111111111111111V8Ji";
  const SSHORT = L.short(SADDR);
  const sWithCode = { id: 5, chain_id: 5, kind: "linear", total_display: "1,000 LEZ", locked_display: "500 LEZ", address_base58: SADDR, creator: HEXID, mine: { creator: true } };
  check("N8: scheduleHeading, scheduleTitle, unvestedRow, confirmText, nextLine, and createSummary use the short schedule code", [
    L.scheduleCodeShort(SADDR),
    L.scheduleHeading(sWithCode),
    L.scheduleTitle(sWithCode),
    L.unvestedRow(sWithCode, NAMES, NOW).label,
    L.confirmText("cancel", sWithCode, NAMES),
    L.confirmText("irrevocable", sWithCode, NAMES),
    L.nextLine("create", { id: 5, code: SADDR }),
    L.createSummary({ summary: "S", amount_display: "1,000 LEZ", beneficiary_base58: ID, schedule_address: SADDR }, "alice"),
    qml.includes("Logic.scheduleHeading(root.selected)"),
    qml.includes('Logic.nextLine("create", { id: id, code: built.schedule_address || "", name: nm })')
  ], [
    SSHORT,
    "Schedule 5 · " + SSHORT,
    "Schedule 5 · " + SSHORT + " · evenly · 1,000 LEZ",
    "Schedule 5 · " + SSHORT + " · 1,000 LEZ from alice",
    "Cancel schedule 5 (" + SSHORT + ")? The locked amount 500 LEZ (as of now; what has vested grows every minute, so the refund can be slightly smaller when it lands) goes back to you. This can't be undone.",
    "Make schedule 5 (" + SSHORT + ") irrevocable? Nobody can cancel it after this. This can't be undone.",
    "Schedule " + SSHORT + " is live. It shows up in their Vest by itself. If it doesn't, send them its schedule code (Copy schedule code, below).",
    "Create a Vest schedule (" + SSHORT + "): 1,000 LEZ from this account, to alice (" + L.short(ID) + ")",
    true,
    true
  ]);

  // M3: canonical token program restriction UI helpers & Main.qml/Field.qml wiring.
  const fieldQml = readFileSync(new URL("./qml/kit/Field.qml", import.meta.url), "utf8");
  check("M3: NON_CANONICAL_TOKEN, tokenProgramLocked, hiddenSchedulesLine, and importProblem", [
    L.NON_CANONICAL_TOKEN,
    L.tokenProgramLocked({ network: { token_program_pinned: true } }),
    L.tokenProgramLocked({ network: { token_program_pinned: false } }),
    L.tokenProgramLocked(null),
    L.hiddenSchedulesLine([], []),
    L.hiddenSchedulesLine([{ address_base58: SADDR, reason: L.NON_CANONICAL_TOKEN }], []),
    L.hiddenSchedulesLine([{ address_base58: SADDR }], [SADDR, "OtherScheduleAddr111111111111111111111111"]),
    L.importProblem(SADDR, L.NON_CANONICAL_TOKEN),
    fieldQml.includes("property bool readOnly: false") && fieldQml.includes("readOnly: field.readOnly"),
    qml.includes('"vest.hiddenNonCanonical"'),
    qml.includes('"vest.tokenProgramPinnedNote"'),
    qml.includes('"vest.customTokenCanonicalNote"'),
    qml.includes("readOnly: root.tokenProgramLocked")
  ], [
    "Vest only accepts tokens made with the network's token program.",
    true,
    false,
    false,
    "",
    "Hid 1 schedule: Vest only accepts tokens made with the network's token program.",
    "Hid 2 schedules: Vest only accepts tokens made with the network's token program.",
    "Vest only accepts tokens made with the network's token program.",
    true,
    true,
    true,
    true,
    true
  ]);
}

// ── 0.9.1: token schedules through Names Wallet 0.21 (call_reaches_tokens) ───────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("0.9.1: Names Wallet carries token calls only with call_reaches_tokens", [
    L.namesReachesTokens(["call_reads_clock", "call_reaches_tokens"]),
    L.namesReachesTokens(["call_reads_clock"]),
    L.namesReachesTokens(null),
  ], [true, false, false]);
  check("0.9.1: an older Names Wallet: token create and claim say so in one plain line; LEZ is unchanged", [
    L.tokenWriteProblem(["call_reads_clock"], true, "create"),
    L.tokenWriteProblem(["call_reads_clock"], true, "claim"),
    L.tokenWriteProblem(["call_reads_clock"], true, "manage"),
    L.tokenWriteProblem(["call_reads_clock"], false, "create"),
    L.tokenWriteProblem(["call_reads_clock", "call_reaches_tokens"], true, "claim"),
  ], [
    "Update Names Wallet to 0.21.0 to create or claim token schedules publicly.",
    "Update Names Wallet to 0.21.0 to create or claim token schedules publicly.",
    "Update Names Wallet to 0.21.0 to cancel or change token schedules.",
    "",
    "",
  ]);
  check("0.9.1: a claim with no holding of the token offers its set-up first", L.holdingSetupOffer({ token_name: "VESTTEST", token_base58: "A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm" }), {
    title: "Set up your VESTTEST holding first?",
    button: "Set up your VESTTEST holding",
    line: "Your account has no VESTTEST holding yet, so it can't receive this claim. Set up your VESTTEST holding first (one approval in Names Wallet); the claim follows once that has landed.",
  });
  check("0.9.1: an unnamed token is named by its short id", L.setupTokenName({ token_name: null, token_base58: "A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm" }), "token A8gixP…bVzm");
  const raw = "A call reads only one account of another program: the network clock, {\"account\": \"4BdcjoXkq786TMWcBGGHqcxeLYMZmn17rL4eM9ZyRWNT\", \"program\": \"7timEoFDdtDAjQdKWNB5GFAHBAtZy6j1hfu6UKvjoki2\"}";
  const mapped = L.namesCallError(raw);
  check("0.9.1: Names' raw refusal becomes a plain sentence, the raw text kept as the detail", [
    mapped.line,
    mapped.line.includes("{") || mapped.line.includes("4Bdcjo"),
    mapped.detail,
  ], [
    "Names Wallet can't carry this call yet: it reaches the network token program's accounts, which needs Names Wallet 0.21.0 or later on Vest's network. Nothing was sent.",
    false,
    L.clean(raw),
  ]);
  check("0.9.1: other Names refusals in plain words, never JSON", [
    L.namesCallError("a program call has the network's token program as its root only to set up the empty holding of a token").line,
    L.namesCallError("call request_access first").line,
    L.namesCallError("this app already has 4 requests waiting; wait for the person to answer them").line,
    L.namesCallError("{\"weird\": true}").line,
  ], [
    "Names Wallet refused the token holding set-up. Update Names Wallet to 0.21.0 or later, then try again. Nothing was sent.",
    "Vest isn't connected to Names Wallet any more. Connect again, then try again. Nothing was sent.",
    "Names Wallet has too many requests from Vest waiting. Answer or reject them in Names Wallet, then try again.",
    "Names Wallet refused this request. Nothing was sent.",
  ]);
  check("0.9.1: Main.qml checks call_reaches_tokens, offers the holding set-up and maps Names errors", [
    qml.includes("Logic.namesReachesTokens(wallet.features)"),
    qml.includes('"vest.tokenNeedsNamesUpdate"'),
    qml.includes('"vest.tokenClaimNeedsNamesUpdate"'),
    qml.includes('"vest.setupHoldingButton"'),
    qml.includes("function setupHolding()"),
    qml.includes("r.needs_holding === true"),
    qml.includes("Logic.namesCallError(e.error)"),
    qml.includes("Logic.namesCallError(r.error)"),
    /say\(e\.error, true\)/.test(qml),
  ], [true, true, true, true, true, true, true, true, false]);
}

// ── 0.9.1 round-5 fixes ─────────────────────────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const ADDR = "A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm";
  check("R5-1: a token claim to the public account is not offered without Names Wallet 0.21", [
    qml.includes("readonly property bool publicTokenClaimBlocked"),
    qml.includes('onPressed: if (!root.publicTokenClaimBlocked) root.claimDest = "public"'),
    qml.includes("text: Logic.TOKEN_PUBLIC_CLAIM_BLOCKED"),
    L.TOKEN_PUBLIC_CLAIM_BLOCKED,
  ], [true, true, true, "A token schedule can be claimed to your public account only with Names Wallet 0.21.0 or later. Update Names Wallet, or claim to a private account."]);
  check("R5-4: Create and a change of kind or token clear the last receipt and create result", [
    qml.includes("function clearCreateResult()"),
    qml.includes("onCKindChanged: { clearCreateError(); clearCreateResult() }"),
    qml.includes("onCTokenDefChanged: { clearCreateError(); clearCreateResult() }"),
    // One handler per property: QML refuses to load a file that sets a handler twice.
    ["onCKindChanged:", "onCTokenDefChanged:", "onCAssetModeChanged:", "onVisibleChanged:"].every((h) => qml.split(h).length === 2),
    qml.slice(qml.indexOf("function doCreate()"), qml.indexOf("function doCreate()") + 80).includes("receipt = null"),
  ], [true, true, true, true, true]);
  const refusal = L.tokenCheckResult(ADDR, { ok: false, error: "Vest only accepts tokens made with the network's token program." });
  check("R5-5: the typed token is checked; a refusal shows under the field and stops Create", [
    L.tokenCheckLine({ checking: true }),
    L.tokenCheckLine(refusal),
    L.tokenCheckProblem(refusal, ADDR),
    L.tokenCheckProblem(refusal, ADDR + "x"),
    L.tokenCheckProblem({ text: ADDR, checking: true }, ADDR),
    L.tokenCheckLine(L.tokenCheckResult(ADDR, { ok: true, name: "VESTTEST" })),
    L.tokenCheckProblem(L.tokenCheckResult(ADDR, { ok: true, name: "VESTTEST" }), ADDR),
    qml.includes("Timer { id: tokenCheckTimer; interval: 700"),
    qml.includes('call("check_token", [t]'),
  ], ["Checking the token…", "Vest only accepts tokens made with the network's token program.", "Vest only accepts tokens made with the network's token program.", "", "", "Token: VESTTEST", "", true, true]);
  check("R5-6: the public claim sheet says the fee once, and the amount grows", [
    L.publicFeeLine("alice"),
    qml.includes('"This is the amount now. It grows every minute, so Names Wallet may show slightly more."'),
    qml.includes('"shown by Names Wallet before you approve"'),
  ], ["Names Wallet shows it before you approve. It is paid from alice.", true, false]);
  check("R5-7: the claim button is short at narrow widths", qml.includes('root.width < 480 && !(root.confirm && root.confirm.isPrivate) ? "Claim"'), true);
  check("R5-8: the private fee step shows the time so far and why", [
    L.privateFeeWaitLine(1000, 1000 + 75000),
    L.privateFeeWaitLine(1000, 1000 + 9000).endsWith("(9 s so far)"),
    qml.includes('"vest.privateFeeWait"'),
  ], ["Names Wallet runs the claim once without proving to size the fee. This usually takes about a minute, longer on a busy computer. (1 min 15 s so far)", true, true]);
  check("R5-9: balances are read again on each scan tick and when Vest is shown", [
    qml.includes("root.discoverOnce()") && qml.includes("root.refreshBalances()") && qml.indexOf("root.discoverOnce()", qml.indexOf("id: scanTimer")) < qml.indexOf("root.refreshBalances()", qml.indexOf("id: scanTimer")),
    qml.includes("onVisibleChanged: if (visible) refreshBalances()"),
    qml.includes('if (tab === "pay" || tab === "settings") refreshBalances()'),
  ], [true, true, true]);
  check("scan: an RPC error is retried with backoff, not after a minute", [
    [1, 2, 3, 6, 10].map(L.scanRetryDelay),
    qml.includes("scanRetryTimer.interval = Logic.scanRetryDelay(scanFailures)"),
  ], [[2000, 4000, 8000, 60000, 60000], true]);
}

// ── 0.9.1 round-6 fixes ─────────────────────────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const ADDR = "A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm";
  const refused = L.tokenCheckResult(ADDR, { ok: false });
  const accepted = L.tokenCheckResult(ADDR, { ok: true, name: "VESTTEST" });
  check("R6-5: no 'checks again' hint under the canonical-token refusal", [
    L.customTokenStatus(ADDR, [], true, refused),
    L.customTokenStatus(ADDR, [], true, accepted),
    L.customTokenStatus(ADDR, [], true, { text: ADDR, checking: true }),
    L.customTokenStatus(ADDR + "1", [], true, refused) !== "",
    L.customTokenStatus("", [], true, refused),
    qml.includes("root.tokenHoldingsLoaded, root.customTokenCheck)"),
    qml.includes('visible: customTokenField.text.trim() !== "" && text !== ""'),
  ], [
    "",
    "This paying account doesn't show a holding of that token yet. Vest checks again before sending.",
    "This paying account doesn't show a holding of that token yet. Vest checks again before sending.",
    true,
    "Enter the token's definition address.",
    true,
    true,
  ]);

  // Every on<Prop>Changed handler on the root object is set once: QML refuses a file that sets one twice.
  const rootHandlers = qml.split("\n").filter((l) => /^    on[A-Z]\w*Changed:/.test(l)).map((l) => l.trim().split(":")[0]);
  check("R6-6: a new claim destination clears the last claim result; one handler per property", [
    qml.split("onClaimDestChanged:").length,
    qml.slice(qml.indexOf("onClaimDestChanged:"), qml.indexOf("onClaimDestChanged:") + 160).includes('if (resultAt === "claim")'),
    rootHandlers.length > 5 && new Set(rootHandlers).size === rootHandlers.length,
  ], [2, true, true]);

  const pending = { request: "r1", state: "pending" };
  const early = { request: "r1", state: "running", phase: "prove" };
  const submitting = { request: "r1", state: "running", phase: "submit" };
  const sent = { request: "r1", state: "sent" };
  const both = (w, r, p) => [L.claimCancelShown(w, r), L.claimWithdrawShown(w, r, p)];
  check("the transfer box says who a name points to", [
    L.transferToLine("alice", { ok: true, base58: "7vU4ESabcdefghijkx3po", name: "alice" }).text.startsWith("Goes to alice · "),
    L.transferToLine("alise", { ok: false, error: "unknown LNS name" }).ok,
    qml.includes("text: root.transferTo ? root.transferTo.text"),
    qml.includes("if (!Logic.payeeLookupNow(t, when)) return\n        if (transferTo !== null"),
  ], [true, false, true, true]);
  check("a pending token holding set-up offers 'Withdraw the request', not 'Don't claim'",
    [both("setup", pending, false), both("setup", pending, true)], [[false, true], [false, true]]);
  check("R6-7: 'Don't claim' and 'Withdraw the request' never show together", [
    both("", null, true),
    both("", pending, true),
    both("", early, true),
    both("", submitting, true),
    both("", sent, true),
    both("claim", pending, false),
    both("", pending, false),
    qml.includes("Logic.claimCancelShown(root.workingOn, root.claimRequest)"),
    qml.includes("Logic.claimWithdrawShown(root.workingOn, root.claimRequest, !!(root.confirm && root.confirm.isPrivate))"),
  ], [
    [true, false],
    [true, false],
    [false, true],
    [false, false],
    [false, false],
    [false, true],
    [true, false],
    true,
    true,
  ]);

  const A1 = "11".repeat(32), A2 = "22".repeat(32), A3 = "33".repeat(32);
  check("R6-8: 'still looking' until the scan is done, and which account Vest acts for", [
    L.scanWaitLine(null),
    L.scanWaitLine({ done: false, from_block: 0, to_block: 12000, tip: 345678 }),
    L.actingForLine([], {}),
    L.actingForLine(null, {}),
    L.actingForLine([{ id: A1, base58: L.base58Of(A1), name: "alice" }], {}),
    L.actingForLine([{ id: A1, base58: L.base58Of(A1) }], {}),
    L.actingForLine([{ id: A1, base58: L.base58Of(A1) }], { [A1]: "bob" }),
    L.actingForLine([{ id: A1, base58: L.base58Of(A1), name: "alice" }, { id: A2, base58: L.base58Of(A2) }, { id: A3, base58: L.base58Of(A3) }], {}),
    L.actingForLine([{ id: A1, base58: L.base58Of(A1), name: "alice" }, { base58: "Zz9", "private": true }], {}),
    L.actingForLine([{ base58: "Zz9", "private": true }, { account: "Private/Yy8", account_kind: "private" }], {}),
    qml.includes("visible: root.tab === \"claimable\" && root.chainOpen && root.scanDone && !root.loading && !root.listPending && root.claimableSchedules.length === 0"),
    qml.includes("root.scanDone && !root.loading && !root.listPending && root.unvestedSchedules.length === 0"),
    qml.includes("visible: root.receiveScanWaiting"),
    qml.includes("Heading { text: Logic.scanWaitLine(root.scan || root.scanSeen) }"),
    qml.includes("scanDone = true"),
    qml.slice(qml.indexOf("function resetScan()"), qml.indexOf("function startScan()")).includes("scanDone = false"),
    qml.includes("text: root.actingForText"),
  ], [
    "Still looking for schedules on the chain…",
    "Up to block 12,000 of 345,678 · 0 found",
    "",
    "",
    "Acting for alice · " + L.short(L.base58Of(A1)),
    "Acting for " + L.short(L.base58Of(A1)),
    "Acting for bob · " + L.short(L.base58Of(A1)),
    "Acting for alice · " + L.short(L.base58Of(A1)) + " and 2 more",
    "Acting for alice · " + L.short(L.base58Of(A1)) + " and 1 private account",
    "Acting for 2 private accounts",
    true, true, true, true, true, true, true,
  ]);
}

// ── 0.9.2 round-7 fixes ─────────────────────────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const TX = "a09ad2801065b847257acdc7ae7e6026af60a39e6ba7f19c9b9ae15d76a2a2db";
  const cancelled = { id: "9", cancelled: true, refund: "1999886", refund_display: "1,999,886 VESTTEST" };
  check("R7-1: the cancel line says what moved once read, 'about' until then (tokens and LEZ)", [
    L.cancelRefund(cancelled),
    L.cancelRefund({ id: "9", cancelled: false, refund_display: null }),
    L.cancelRefund({ id: "9", cancelled: true }),
    L.cancelRefund(null),
    L.cancelResultLine("9", "4dCroP…Fa7a", "", "1,999,979 VESTTEST", true, TX),
    L.cancelResultLine("9", "4dCroP…Fa7a", "1,999,886 VESTTEST", "", false, TX),
    L.cancelResultLine("3", "", "", "400,000 LEZ", false, ""),
    L.cancelResultLine("11", "BaFNWN…MeR2", "", "99,800 LEZ", true, TX),
    L.confirmedLine("cancel", "1,999,886 VESTTEST", TX),
    L.confirmedLine("cancel", "", TX),
    L.confirmedLine("claim", "5 LEZ", ""),
  ], [
    "1,999,886 VESTTEST",
    "",
    "",
    "",
    "Cancelled schedule 9 · 4dCroP…Fa7a. About 1,999,979 VESTTEST went back to the creator (the exact refund is what was still locked when the block landed) · transaction a09ad2…a2db.",
    "Cancelled schedule 9 · 4dCroP…Fa7a. 1,999,886 VESTTEST went back to the creator · transaction a09ad2…a2db.",
    "Cancelled schedule 3. 400,000 LEZ went back to the creator.",
    "Cancelled schedule 11 · BaFNWN…MeR2. About 99,800 LEZ went back to the creator (the exact refund is what was still locked when the block landed) · transaction a09ad2…a2db.",
    "Confirmed on the chain. 1,999,886 VESTTEST went back to the creator · transaction a09ad2…a2db.",
    "Confirmed on the chain · transaction a09ad2…a2db.",
    "Confirmed on the chain.",
  ]);
  const readChain = qml.slice(qml.indexOf("function readChain()"), qml.indexOf("function resetScan()"));
  check("R7-1: Main.qml keeps the landed cancel and upgrades its line from the chain read", [
    qml.includes("say(Logic.cancelResultLine(Logic.scheduleNumber(s), cancelCode, \"\", built.amount_display, Logic.vestsOverTime(s), tx)"),
    qml.includes("cancelLanded = { id: String(s.id), number: Logic.scheduleNumber(s), code: cancelCode, tx: tx, line: resultLine }"),
    readChain.includes("Logic.cancelRefund(findById(schedules, cl.id))"),
    readChain.includes("resultLine !== cl.line"),
    readChain.includes("Logic.confirmedLine(pa.kind, Logic.cancelRefund(afterPending), pa.tx)"),
    qml.includes("went back to the creator\" + (tx"),
  ], [true, true, true, true, true, false]);

  const P1 = "4gqTipjNAXS9yS7HBzAHwDwNYK9zmShAFDnfuvdFxwND", P2 = "7nKjuSe9zRbBbLZhkDzUKBoG2MCs7VTmTygiPPu46SSW";
  const granted = [{ account: "Public/" + P1, account_kind: "public" }, { account: "Public/" + P2, account_kind: "public" }, { account: "Private/Zz9", account_kind: "private" }];
  check("R7-2: re-sharing says the shared accounts stay shared when kept ticked, and says so when one wasn't", [
    L.shareHint(granted, ["", P2]),
    L.shareHint(granted, [P2, P1]),
    L.shareHint(granted, ["Nope"]),
    L.shareHint([{ account: "Private/Zz9" }], [P1]),
    L.shareHint(null, null),
    L.sharePrivateLine(1, "Public/" + P1),
    L.sharePrivateLine(2, "Public/" + P1),
    L.sharePrivateLine(1, ""),
    L.reshareLine([], [{ account: "Public/" + P1 }]),
    L.reshareLine(["Public/" + P1], [{ account: "Public/" + P1 }, { account: "Private/Zz9" }]),
    L.reshareLine(["Public/" + P1, "Private/Old"], [{ account: "Private/Zz9" }]),
    L.reshareLine(["Public/" + P1, "Public/" + P2], [{ account: "Private/Zz9" }]),
  ], [
    "Public/" + P2,
    "Public/" + P2,
    "Public/" + P1,
    "",
    "",
    "To claim privately, share a private account with Vest. Names Wallet asks again which accounts Vest may see: keep your public account 4gqTip…xwND ticked so it stays shared, and tick a private account too.",
    "To claim privately, share a private account with Vest. Names Wallet asks again which accounts Vest may see: keep the 2 accounts Vest sees now ticked so they stay shared, and tick a private account too.",
    "To claim privately, share a private account with Vest. Names Wallet asks again which accounts Vest may see; tick a private account there.",
    "Connected.",
    "Connected.",
    "Connected. Vest no longer sees your public account 4gqTip…xwND: it wasn't ticked in Names Wallet. To share it again, disconnect in Settings and connect again.",
    "Connected. Vest no longer sees 2 of the public accounts it saw before: they weren't ticked in Names Wallet. To share them again, disconnect in Settings and connect again.",
  ]);
  const share = qml.slice(qml.indexOf("function sharePrivateAccount()"), qml.indexOf("function savePendingPrivateClaim("));
  const connect = qml.slice(qml.indexOf("function connectNames("), qml.indexOf("// ── Reading"));
  check("R7-2: Main.qml keeps 'Paid from' across a re-share, keeps Names' full sheet (no hint) and checks what came back", [
    share.indexOf("var sharedBefore = (wallet.accounts || [])") >= 0 && share.indexOf("var sharedBefore") < share.indexOf("wallet.disconnect("),
    share.includes("connectNames(sharedBefore)"),
    share.includes("creatorWanted = keepCreator"),
    connect.includes('wallet.connect("To show your schedules and claim what has unlocked for you", {}, {'),
    connect.includes("Logic.reshareLine(sharedBefore || [], wallet.accounts)"),
    qml.includes("creatorWanted !== \"\" && findById(publicAccounts, creatorWanted) ? creatorWanted"),
    qml.includes("text: Logic.sharePrivateLine(root.publicAccounts.length,"),
  ], [true, true, true, true, true, true, true]);

  const meta = JSON.parse(readFileSync(new URL("./metadata.json", import.meta.url), "utf8"));
  check("0.11.0: app version (read-only + signer picker; module 0.10.0, >=0.10.0)", meta.version, "0.11.5");
}

// ── 0.9.3 round-9 fixes ─────────────────────────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const BEN = "22".repeat(32), OTHER1 = "33".repeat(32), OTHER2 = "44".repeat(32), OTHER3 = "55".repeat(32);
  const TOK = "62".repeat(32), OTOK = "63".repeat(32);
  const b = (h) => L.base58Of(h);
  const holding = (acct, def, name) => ({ account: acct, account_base58: b(acct), definition: b(def), definition_hex: def, name: name, balance: "5" });
  const sched = L.fromModule({ id: "4", beneficiary: BEN, token: TOK, token_base58: b(TOK), token_name: "VESTTEST", kind: { type: "linear" } });
  const lez = L.fromModule({ id: "5", beneficiary: BEN, token: "LEZ", kind: { type: "linear" } });
  const accounts = [
    { id: BEN, base58: b(BEN), name: "alice", "private": false },
    { id: OTHER1, base58: b(OTHER1), name: null, "private": false },
    { id: OTHER2, base58: b(OTHER2), name: "bob", "private": false },
    { id: OTHER3, base58: b(OTHER3), "private": false },
    { id: "66".repeat(32), base58: "Zz9", "private": true },
  ];
  const holdings = [holding(OTHER1, TOK, "VESTTEST"), holding(OTHER2, OTOK, "GOLD"), holding(BEN, OTOK, "GOLD")];

  // C1
  check("C1: an answer from before a disconnect, or while disconnected, is dropped", [
    L.answerCurrent(3, 3, true), L.answerCurrent(2, 3, true), L.answerCurrent(3, 3, false), L.answerCurrent(3, 3, undefined),
  ], [true, false, false, false]);
  check("C1: Connect is always reachable while disconnected (the steps card shows)", [
    L.guideShown(false, false, true, "claimable"),
    L.guideShown(false, false, true, "unvested"),
    L.guideShown(false, false, false, "settings"),
    L.guideShown(false, true, true, "claimable"),
    L.guideShown(false, true, false, "pay"),
    L.guideShown(false, true, false, "settings"),
    L.guideShown(true, true, true, "settings"),
  ], [true, true, false, false, true, false, true]);
  const readAccountsBlock = qml.slice(qml.indexOf("function readAccounts()"), qml.indexOf("function pickWorkingDest()"));
  const holdingsBlock = qml.slice(qml.indexOf("function readTokenHoldings()"), qml.indexOf("function scheduleBalanceRetry("));
  const readChainBlock = qml.slice(qml.indexOf("function readChain()"), qml.indexOf("function resetScan()"));
  const discBlock = qml.slice(qml.indexOf("function onDisconnected()"), qml.indexOf("function discoverOnce()"));
  const acctGuard = 'Logic.answerCurrent(gen, root.connGen, root.hasSigner)';
  const listGuard = 'Logic.listAnswerCurrent(gen, root.connGen, root.canReadChain, root.loading, ';
  check("C1: Main.qml drops stale accounts, holdings, now and list answers and bumps the generation on disconnect", [
    readAccountsBlock.includes("var gen = connGen") && readAccountsBlock.indexOf(acctGuard) < readAccountsBlock.indexOf("applyWalletAccounts(a.accounts"),
    holdingsBlock.includes("var gen = connGen") && holdingsBlock.indexOf(acctGuard) < holdingsBlock.indexOf("tokenHoldings = r.holdings"),
    // vt2 item 2 + Job P #3: readClock and readChain guard via listAnswerCurrent (before loading = false).
    readChainBlock.includes(listGuard + 'l)') && readChainBlock.includes("readClock(false)")
      && qml.slice(qml.indexOf("function readClock(refresh)"), qml.indexOf("function findById(")).includes('if (!n.ok || !' + listGuard + 'n)) return'),
    readChainBlock.indexOf("if (!stillCurrent) return") < readChainBlock.indexOf("schedules = Logic.mergeScheduleList("),
    readChainBlock.indexOf('call("settings"') < readChainBlock.indexOf("if (!stillCurrent) return"),
    discBlock.includes("connGen += 1") && discBlock.includes("grantedAccounts = []"),
    qml.includes("readonly property bool showGuide: Logic.guideShown(guideOpen, connected, guideDone, tab)"),
  ], [true, true, true, true, true, true, true]);

  // C11
  check("C11: Create is greyed and refuses presses on one test, and the line above says why", [
    L.createAllowed(true, "", "custom", ""),
    L.createAllowed(true, "", "custom", L.NON_CANONICAL_TOKEN),
    L.createAllowed(true, "", "lez", L.NON_CANONICAL_TOKEN),
    L.createAllowed(false, "", "lez", ""),
    L.createAllowed(true, "update Names", "holding", ""),
    L.createRefusedLine("custom", L.NON_CANONICAL_TOKEN),
    L.createRefusedLine("custom", ""),
    L.createRefusedLine("lez", L.NON_CANONICAL_TOKEN),
    qml.includes("enabledNow: root.createAllowed\n                    enabled: root.createAllowed"),
  ], [true, false, true, false, false,
    "Create is off: Vest only accepts tokens made with the network's token program. Choose another token, or pay in LEZ.",
    "", "", true]);

  // Item 3 (updated for RULE FROM THE OWNER): no other-public-account picker for token schedules;
  // native LEZ schedules keep "Another of my accounts", while token schedules return [].
  const dests = L.claimDestinations(sched, accounts, holdings, true, false, {});
  check("one account per token: claimDestinations returns [] for token schedules and lists other public accounts for LEZ only", [
    dests,
    L.claimDestinations(lez, accounts, holdings, true, false, {}).map(d => [d.id, d.status, d.detail, d.usable]),
    L.claimDestinations(null, accounts, holdings, true, false, {}),
    L.claimDestinations(lez, [accounts[0]], holdings, true, false, {}),
  ], [
    [],
    [
      ["Public/" + b(OTHER1), "lez", "Receives LEZ", true],
      ["Public/" + b(OTHER2), "lez", "Receives LEZ", true],
      ["Public/" + b(OTHER3), "lez", "Receives LEZ", true],
    ],
    [],
    [],
  ]);
  check("claim to another of my accounts: the destination stays while still shared", [
    L.destinationKept("public", accounts, []),
    L.destinationKept("Public/" + b(OTHER1), accounts, []),
    L.destinationKept("Public/" + b("77".repeat(32)), accounts, []),
    L.destinationKept("Private/Zz9", accounts, ["Private/Zz9"]),
    L.destinationKept("Private/Gone", accounts, ["Private/Zz9"]),
  ], [true, true, false, true, false]);
  check("claim to another of my accounts: the line under the choices and the set-up offer for that account", [
    L.destinationLine("Public/" + b(OTHER2), sched, "4", { [BEN]: "alice", [OTHER2]: "bob" }),
    L.destinationLine("public", sched, "4", {}),
    L.destinationLine("Private/Zz9", sched, "4", {}),
    L.holdingSetupOfferFor({ token_name: "VESTTEST" }, "bob · " + L.short(b(OTHER2))),
    L.approveAsLine({ isPrivate: false, approveAs: OTHER2 }, { [OTHER2]: "bob" }),
    L.approveAsLine({ isPrivate: false, approveAs: "" }, {}),
    L.approveAsLine({ isPrivate: true, approveAs: OTHER2 }, {}),
    L.approveAsLine(null, {}),
  ], [
    "A public claim pays bob · " + L.short(b(OTHER2)) + " in the open: anyone can see the amount and where it went. You approve it in Names Wallet as alice · " + L.short(b(BEN)) + ", the account the schedule pays.",
    "A public claim pays your account in the open: anyone can see the amount and where it went.",
    "A private claim goes to a one-time address that only your wallet can link to your private account. Proving runs on this computer and takes about 4 minutes on a recent Mac.",
    {
      title: "Set up a VESTTEST holding on bob · " + L.short(b(OTHER2)) + " first?",
      button: "Set up the VESTTEST holding",
      line: "bob · " + L.short(b(OTHER2)) + " has no VESTTEST holding yet, so it can't receive this claim. Set it up first: in Names Wallet, approve as bob · " + L.short(b(OTHER2)) + ". The claim follows once that has landed.",
    },
    "In Names Wallet, approve as bob · " + L.short(b(OTHER2)) + ".",
    "", "", "",
  ]);
  const beginClaimBlock = qml.slice(qml.indexOf("function beginClaim()"), qml.indexOf("function beginPrivateClaim("));
  check("claim to another of my accounts: Main.qml builds it with claim_call_to and keeps the destination", [
    beginClaimBlock.includes('call("claim_call_to", [Logic.scheduleArg(s), to], built, 120000)'),
    beginClaimBlock.includes('call("claim_call", [Logic.scheduleArg(s)], built, 120000)'),
    beginClaimBlock.includes('var to = claimDest.indexOf("Public/") === 0 ? claimDest : ""'),
    qml.includes("model: root.otherDestinations"),
    qml.includes('onPressed: if (otherDest.modelData.usable) root.claimDest = otherDest.modelData.id'),
    qml.includes('root.claimDest === "public" || root.claimDest.indexOf("Public/") === 0 ? root.beginClaim() : root.beginPrivateClaim(root.claimDest)'),
    qml.includes("if (!Logic.destinationKept(claimDest, publicAccounts, privateAccountList.map(Logic.privateAccountId)))"),
  ], [true, true, true, true, true, true, true]);
  const rust = readFileSync(new URL("./module/rust-lib/src/lib.rs", import.meta.url), "utf8");
  const modMeta = JSON.parse(readFileSync(new URL("./module/metadata.json", import.meta.url), "utf8"));
  const appMeta = JSON.parse(readFileSync(new URL("./metadata.json", import.meta.url), "utf8"));
  check("claim to another of my accounts: the module offers claim_call_to (0.8.2) and Vest 0.11.0 needs module 0.10.0", [
    rust.includes("fn claim_call_to(&mut self, id: String, to: String) -> String;"),
    modMeta.version,
    appMeta.dependencies.filter(d => d.name === "vesting")[0].version,
  ], [true, "0.10.2", ">=0.10.1"]);

  // Item 4 (updated for Job G ATA): with ATA configured (default), a beneficiary holding another
  // token NEVER blocks public claims (they go to the fixed ATA). Only when a custom network has
  // no ATA program (`ataConfigured === false`) does slotTakenLine warn.
  check("slot taken: said before any press when beneficiary holds another token and no account holds this token", [
    L.slotTakenLine(sched, [holding(BEN, OTOK, "GOLD")]), // ATA default -> not blocked!
    L.slotTakenLine(sched, [holding(BEN, OTOK, "GOLD")], false),
    L.slotTakenLine(sched, holdings, false), // OTHER1 holds VESTTEST -> not blocked!
    L.slotTakenLine(sched, [holding(BEN, TOK, "VESTTEST")], false),
    L.slotTakenLine(sched, [], false),
    L.slotTakenLine(lez, holdings, false),
    L.slotTakenLine(null, holdings, false),
    L.slotTakenLine(sched, [holding(BEN, OTOK, null)], false),
  ], [
    "",
    "Your account " + L.short(b(BEN)) + " already holds GOLD, so it can't hold VESTTEST too. Claim privately instead.",
    "", "", "", "", "",
    "Your account " + L.short(b(BEN)) + " already holds token " + L.short(b(OTOK)) + ", so it can't hold VESTTEST too. Claim privately instead.",
  ]);
  const lezDests = L.claimDestinations(lez, accounts, holdings, true, false, {});
  check("slot taken: workingDestination picks usable destination or falls back to private", [
    L.workingDestination(lezDests, ["Private/Zz9"]),
    L.workingDestination([], ["Private/Zz9"]),
    L.workingDestination([], []),
    L.workingDestination([], null),
  ], ["Public/" + b(OTHER1), "Private/Zz9", "", ""]);
  check("slot taken: Main.qml shows the warning, guards public choice and preselects only over the default", [
    qml.includes('objectName: "vest.slotTakenLine"'),
    qml.includes('enabled: root.isTokenSelected ? !!(root.receiverToken && root.receiverToken.ready) : root.slotTakenText === ""'),
    qml.includes('if (claimDest !== "public" || confirm !== null || !selected || slotTakenText === "") return'),
    qml.includes('if (claimDest.indexOf("Public/") === 0 && confirm === null && !(chosenOther && chosenOther.usable)) pickQuietly(function() { claimDest = "public" })'),
    qml.includes("enabledNow: root.claimDestUsable"),
  ], [true, true, true, true, true]);

  // Item 5
  check("acting for: what Names Wallet gave just now", [
    L.actingForLine(L.grantedRows([{ account: "Public/" + b(OTHER1), account_kind: "public" }, { account: "Private/Zz9", account_kind: "private" }]), {}),
    L.actingForLine(L.grantedRows([{ account: "Public/" + b(OTHER2), account_kind: "public" }]), { [OTHER2]: "bob" }),
    L.grantedRows(null),
    qml.includes('Logic.actingForLine(\n        activeSigner === "names" && grantedAccounts.length ? grantedAccounts : accounts,\n        names,'),
    qml.includes("root.grantedAccounts = Logic.grantedRows(granted)"),
  ], [
    "Acting for " + L.short(b(OTHER1)) + " and 1 private account",
    "Acting for bob · " + L.short(b(OTHER2)),
    [], true, true,
  ]);
  check("still looking: the card keeps the last block numbers across a reconnect", [
    L.scanWaitLine(null || { done: false, to_block: 7989, tip: 10282 }),
    qml.includes("if (r.tip) scanSeen = r"),
    qml.slice(qml.indexOf("function resetScan()"), qml.indexOf("function startScan()")).includes("scanSeen"),
    qml.slice(qml.indexOf("function saveNetwork()"), qml.indexOf("function doImport()")).includes("scanSeen = null"),
  ], ["Up to block 7,989 of 10,282 · 0 found", true, false, true]);
  const disclosure = "Privacy disclosure — claim to a private account\nClaiming 611,061 LEZ from schedule 0.\nVisible on-chain: the claim amount (611,061 LEZ), the beneficiary address (4gqTipjNAXS9yS7HBzAHwDwNYK9zmShAFDnfuvdFxwND), and the vesting schedule address.\nThe fee is paid in public from alice (4gqTip…).\nNot traceable: the destination private account (Private/E4nLMPqtAXS9yS7HBzAHwDwNYK9zmShAFDny7FzLY) and any subsequent movements of the claimed tokens.\nA one-time address receives it; only your wallet can link it to your account.";
  check("privacy disclosure: a title and paragraphs, long ids shortened", L.disclosureParts(disclosure), {
    title: "Privacy disclosure — claim to a private account",
    paragraphs: [
      "Claiming 611,061 LEZ from schedule 0.",
      "Visible on-chain: the claim amount (611,061 LEZ), the beneficiary address (4gqTip…xwND), and the vesting schedule address.",
      "The fee is paid in public from alice (4gqTip…).",
      "Not traceable: the destination private account (Private/E4nLMP…FzLY) and any subsequent movements of the claimed tokens.",
      "A one-time address receives it; only your wallet can link it to your account.",
    ],
  });
  check("privacy disclosure: empty text, and Main.qml lays it out with paragraph spacing", [
    L.disclosureParts(""), L.disclosureParts(null),
    qml.includes("model: disclosureBlock.parts.paragraphs"),
  ], [{ title: "", paragraphs: [] }, { title: "", paragraphs: [] }, true]);

  // Hygiene for this round's QML.
  const handlers = [...qml.matchAll(/^\s*(on[A-Z]\w*Changed)\s*:/gm)].map(m => m[1]);
  check("0.9.3: no property has two on<Prop>Changed handlers in Main.qml's root", handlers.filter((h, i) => handlers.indexOf(h) !== i && ["onRecipientIdChanged", "onTabChanged", "onClaimDestChanged", "onConnectedChanged", "onTokenHoldingsChanged"].indexOf(h) >= 0), []);
}

// ── Two deployments: the current Vest and the earlier one, in one list ────────
{
  const OLD = "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN", OLD_TOKEN = "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD";
  const NEW = "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE", NEW_TOKEN = "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y";
  const DEF = "62".repeat(32);
  const ADDR = "4gqTipjNAXS9yS7HBzAHwDwNYK9zmShAFDnfuvdFxwND";
  // As the module's list() writes them: the same on-chain number 0 in both deployments, distinct local ids.
  const current = L.fromModule({ id: 0, chain_id: 0, kind: { type: "linear", start: 0, end: 10 }, total: "10", total_display: "10 LEZ", token: "00".repeat(32),
    program: NEW, token_program: NEW_TOKEN, earlier: false, address_base58: ADDR });
  const older = L.fromModule({ id: 1000000000, number: 0, chain_id: 0, kind: { type: "linear", start: 0, end: 10 }, total: "1000", total_display: "1,000 VESTTEST",
    token: DEF, token_base58: "7nKjuSe9zRbBbLZhkDzUKBoG2MCs7VTmTygiPPu46SSW", token_name: "VESTTEST",
    program: OLD, token_program: OLD_TOKEN, earlier: true, address_base58: ADDR });
  const olderNative = L.fromModule({ id: 1000000001, number: 1, chain_id: 1, kind: { type: "linear", start: 0, end: 10 }, total: "5", total_display: "5 LEZ", token: "00".repeat(32),
    program: OLD, token_program: OLD_TOKEN, earlier: true });

  check("two deployments: each row keeps the program it lives in and its token program", [
    [current.program, current.token_program, L.isEarlier(current)],
    [older.program, older.token_program, L.isEarlier(older)],
  ], [[NEW, NEW_TOKEN, false], [OLD, OLD_TOKEN, true]]);
  check("two deployments: one list, no two rows share an id", [current, older, olderNative].map(s => String(s.id)), ["0", "1000000000", "1000000001"]);
  check("two deployments: a person sees each deployment's own number", [current, older, olderNative].map(L.scheduleNumber), [0, 0, 1]);
  check("two deployments: the earlier one is marked plainly, with its token", [L.deploymentLabel(current), L.deploymentLabel(older), L.deploymentLabel(olderNative)],
    ["", "Earlier Vest (VESTTEST)", "Earlier Vest"]);
  check("two deployments (vt1 item 2): an earlier schedule is \"Earlier schedule N\"; its mark is a line of its own; the current one's are unchanged", [
    L.scheduleHeading(current),
    L.scheduleHeading(older),
    L.scheduleTitle(older),
    L.scheduleTitle({ id: 3, chain_id: 3, kind: "cliff-linear", total_display: "1.5 LEZ" }),
    L.scheduleName(olderNative),
    L.scheduleName({}),
  ], [
    "Schedule 0 · 4gqTip…xwND",
    "Earlier schedule 0 · 4gqTip…xwND",
    "Earlier schedule 0 · 4gqTip…xwND · evenly · 1,000 VESTTEST",
    "Schedule 3 · cliff, then evenly · 1.5 LEZ",
    "Earlier schedule 1",
    "Schedule",
  ]);
  check("two deployments: the cancel sheet names the earlier deployment", [
    /^Cancel schedule 0 \(4gqTip…xwND\) in Earlier Vest \(VESTTEST\)\? /.test(L.confirmText("cancel", { ...older, locked_display: "600 VESTTEST", mine: { creator: true } })),
    /^Cancel schedule 0 \(4gqTip…xwND\)\? /.test(L.confirmText("cancel", { ...current, locked_display: "5 LEZ", mine: { creator: true } })),
  ], [true, true]);
  // Claim and cancel send the schedule's own id, which names its deployment: the module builds
  // the call for that program.
  check("two deployments: claim and cancel send the schedule's own id", [L.scheduleArg(current), L.scheduleArg(older), L.scheduleArg(null)], ["0", "1000000000", ""]);
  check("two deployments: a built call must be for the schedule's own program", [
    L.callProgramProblem({ program: OLD }, older),
    L.callProgramProblem({ program: NEW }, current),
    L.callProgramProblem({ call: { programs: [OLD, OLD_TOKEN] } }, older),
    L.callProgramProblem({ program: NEW }, older),
    L.callProgramProblem({ call: { programs: [NEW] } }, older),
    L.callProgramProblem({}, older),
    L.callProgramProblem({ program: NEW }, { id: 4 }),
  ], [
    "", "", "",
    "Vest built this for another program than the one schedule 0 · 4gqTip…xwND lives in, so nothing was sent. Refresh and try again.",
    "Vest built this for another program than the one schedule 0 · 4gqTip…xwND lives in, so nothing was sent. Refresh and try again.",
    "", "",
  ]);
  check("two deployments: an import of an earlier schedule is told by its own number", [L.scheduleNumber({ id: 1000000002, number: 2, chain_id: 2, earlier: true }), L.scheduleNumber({ id: 7, chain_id: 7 })], [2, 7]);

  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const between = (a, b) => qml.slice(qml.indexOf(a), qml.indexOf(b));
  const claimBlock = between("function beginClaim()", "function beginPrivateClaim(");
  const privateBlock = between("function beginPrivateClaim(", "function openPrivateClaim()");
  const writeBlock = between("function namesWrite(", "function doGrave()") || qml.slice(qml.indexOf("function namesWrite("), qml.indexOf("function namesWrite(") + 3000);
  const graveBlock = between("function doGrave()", "function doSignal(");
  check("two deployments: Main.qml sends the schedule's id and refuses a call for another program", [
    claimBlock.includes('call("claim_call", [Logic.scheduleArg(s)], built, 120000)'),
    claimBlock.includes("var otherProgram = Logic.callProgramProblem(r, s)"),
    privateBlock.includes('call("private_claim_call", [Logic.scheduleArg(s), privateAccount]'),
    privateBlock.includes("var otherProgram = Logic.callProgramProblem(r, s)"),
    writeBlock.includes("var otherProgram = Logic.callProgramProblem(r, targetSchedule)"),
    writeBlock.indexOf("Logic.callProgramProblem(r, targetSchedule)") < writeBlock.indexOf("wallet.proposeCall("),
    graveBlock.includes('namesWrite("cancel:" + s.id, "cancel_call", [Logic.scheduleArg(s)]'),
    qml.includes("Logic.importResultLine(r, inserted, a.account, root.hasSigner)"),
  ], [true, true, true, true, true, true, true, true]);
  // New schedules: the create call is the module's, which builds it for the current program only.
  check("two deployments: the view never names a program when it creates", /create_call", \[[^\]]*program/.test(qml), false);
}

// ── Vest 0.10.1: fixes from the journey round (vt1) ───────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const between = (a, b) => qml.slice(qml.indexOf(a), qml.indexOf(b));
  const OLD = "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN", OLD_TOKEN = "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD";
  const NEW = "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE", NEW_TOKEN = "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y";
  const BEN = "22".repeat(32), OTHER = "33".repeat(32), DEF = "62".repeat(32);
  const b = (h) => L.base58Of(h);
  const holding = (acct, def, name) => ({ account: acct, account_base58: b(acct), definition: b(def), definition_hex: def, name: name, balance: "5" });
  const older = L.fromModule({ id: 1000000003, number: 3, beneficiary: BEN, token: DEF, token_base58: b(DEF), token_name: "VESTTEST", kind: { type: "linear" },
    program: OLD, token_program: OLD_TOKEN, earlier: true });
  const current = L.fromModule({ id: 3, beneficiary: BEN, token: DEF, token_base58: b(DEF), token_name: "VESTTEST", kind: { type: "linear" },
    program: NEW, token_program: NEW_TOKEN, earlier: false });
  const accounts = [{ id: BEN, base58: b(BEN), name: "alice", "private": false }, { id: OTHER, base58: b(OTHER), name: null, "private": false }];

  // Item 1
  const earlierHoldings = [{ program: OLD, token_program: OLD_TOKEN, holdings: [holding(OTHER, DEF, "VESTTEST")] }];
  check("vt1 item 1: an earlier schedule's holdings are its own token program's; a current one's the network's; unknown until read", [
    L.holdingsForSchedule(older, [], earlierHoldings, true),
    L.holdingsForSchedule(current, [holding(BEN, DEF, "VESTTEST")], earlierHoldings, true),
    L.holdingsForSchedule(older, [], earlierHoldings, false),
    L.holdingsForSchedule(older, [], [{ program: OLD, token_program: OLD_TOKEN, holdings: null, error: "busy" }], true),
    L.holdingsForSchedule(older, [], [], true),
    L.holdingsForSchedule({ ...older, program: "" }, [], earlierHoldings, true),
    // Settings name the earlier program: no `earlier` list, and the top-level holdings are its token program's.
    L.holdingsForSchedule(older, [holding(OTHER, DEF, "VESTTEST")], [], true, OLD_TOKEN),
    L.holdingsForSchedule(older, [holding(OTHER, DEF, "VESTTEST")], [], true, NEW_TOKEN),
  ], [[holding(OTHER, DEF, "VESTTEST")], [holding(BEN, DEF, "VESTTEST")], null, null, null, [holding(OTHER, DEF, "VESTTEST")],
    [holding(OTHER, DEF, "VESTTEST")], null]);
  check("vt1 item 1: receiverTokenStatus finds the account holding VESTTEST on the earlier token program automatically (no picker)", [
    L.receiverTokenStatus(older, L.holdingsForSchedule(older, [], earlierHoldings, true), true, [], "names", false, {}).ready,
    L.receiverTokenStatus(older, L.holdingsForSchedule(older, [], earlierHoldings, true), true, [], "names", false, {}).destAccount,
    L.receiverTokenStatus(older, [], false, [], "names", false, {}).loading,
    L.slotTakenLine(older, L.holdingsForSchedule(older, [holding(BEN, "63".repeat(32), "GOLD")], [{ program: OLD, token_program: OLD_TOKEN, holdings: [] }], true)),
  ], [true, L.base58Of(OTHER), true, ""]);
  check("vt1 item 1: Main.qml keeps the earlier holdings and picks them per schedule", [
    between("function readTokenHoldings()", "function scheduleBalanceRetry(").includes("tokenHoldingsEarlier = r.earlier || []"),
    qml.includes("Logic.holdingsForSchedule(selected, tokenHoldings, tokenHoldingsEarlier, tokenHoldingsLoaded, tokenHoldingsProgram)"),
    qml.includes("Logic.claimDestinations(selected, accounts, selectedHoldings || [], selectedHoldings !== null,"),
    qml.includes("Logic.slotTakenLine(selected, selectedHoldings || [], ataConfigured)"),
    between("function onDisconnected()", "function discoverOnce()").includes("tokenHoldingsEarlier = []"),
  ], [true, true, true, true, true]);

  // Item 2
  check("vt1 item 2: every schedule row and the detail page show the mark on a line of its own", [
    (qml.match(/mark: Logic\.deploymentLabel\(modelData\)/g) || []).length,
    qml.includes('objectName: "vest.choiceMark"'),
    qml.includes('objectName: "vest.detailMark"'),
    between("component Choice: Rectangle", "component ChoiceInline").includes("wrapMode: Text.Wrap\n"),
  ], [3, true, true, true]);

  // Item 3
  check("vt1 item 3: an answer belongs on screen only while its schedule is selected on a receiving tab", [
    L.sameSelection(older, older, true),
    L.sameSelection(older, { id: 1000000003 }, true),
    L.sameSelection(older, current, true),
    L.sameSelection(older, older, false),
    L.sameSelection(older, null, true),
  ], [true, true, false, false, false]);
  const claimBlock = between("function beginClaim()", "function beginPrivateClaim(");
  const privateBlock = between("function beginPrivateClaim(", "function openPrivateClaim()");
  check("vt1 item 3: Main.qml drops a claim answer when the selection moved (after Checking… ends, before Names is asked)", [
    claimBlock.indexOf("workingOn = \"\"") < claimBlock.indexOf("Logic.sameSelection(s, root.selected, root.receiving)"),
    claimBlock.indexOf("Logic.sameSelection(s, root.selected, root.receiving)") < claimBlock.indexOf("confirm = {"),
    privateBlock.indexOf("Logic.sameSelection(s, root.selected, root.receiving)") > 0,
    privateBlock.indexOf("Logic.sameSelection(s, root.selected, root.receiving)") < privateBlock.indexOf("wallet.proposePrivateCall("),
    qml.includes("visible: root.confirm !== null && !!root.selected && String(root.confirm.id) === String(root.selected.id)"),
  ], [true, true, true, true, true]);

  check("vt1 item 3: a card left for another schedule (nothing waiting in Names or proving) doesn't hide this one's Check claim", [
    qml.includes('(root.confirm === null || (!root.claimRequest && !root.walletPrivateJob && String(root.confirm.id) !== String(root.selected.id)))'),
  ], [true]);

  // Item 4
  const network = { program: NEW, earlier: [{ program: OLD, token_program: OLD_TOKEN, floor_block: 2690 }] };
  check("vt1 item 4: Settings say what the earlier Vest is, naming its token only when a schedule shows it", [
    L.earlierVestLines(network, [older]),
    L.earlierVestLines(network, [])[0].line,
    L.earlierVestLines({ program: NEW }, [older]),
    L.earlierVestLines(null, null),
  ], [
    [{ program: OLD, token_program: OLD_TOKEN, line: "Earlier Vest: H4BEP7…UeDN, token program DtFUN7…8BzD (VESTTEST). Its schedules can still be claimed and cancelled; new schedules go to Ag79cV…z4WE." }],
    "Earlier Vest: H4BEP7…UeDN, token program DtFUN7…8BzD. Its schedules can still be claimed and cancelled; new schedules go to Ag79cV…z4WE.",
    [], [],
  ]);
  check("vt1 item 4: the boxes' hints are short enough for 390 px", [
    L.nowHint(NEW), L.nowHint("04".repeat(32)), L.nowHint("https://testnet.lez.logos.co"), L.nowHint(""), L.nowHint(null),
  ], ["Now: Ag79cV…z4WE", "Now: 040404…0404", "Now: https://testnet.lez.logos.co", "", ""]);
  const netBlock = between('objectName: "vest.networkDetails"', 'objectName: "vest.saveNetworkButton"');
  check("vt1 item 4: Main.qml shows the earlier Vest with Show and Copy, and no hint shows a whole id", [
    netBlock.includes("Logic.earlierVestLines(root.info ? root.info.network : null, root.schedules)"),
    netBlock.includes('text: root.earlierFull ? "Hide" : "Show"'),
    netBlock.includes('root.copy(earlierVest.modelData.program, "earlier:" + earlierVest.modelData.program)'),
    netBlock.includes('"Now: " + root.info'),
    (netBlock.match(/Logic\.nowHint\(root\.info\.network\./g) || []).length,
  ], [true, true, true, false, 6]);

  // Item 5
  const earlierRefusal = { ok: false, error: "x", definition: b(DEF), name: "VESTTEST", earlier_token_program: OLD_TOKEN, token_program: NEW_TOKEN };
  const said = "VESTTEST is a token of the earlier token program (DtFUN7…8BzD). New schedules use the network's token program FWX7CE…aK2Y: choose a token made there, or pay in LEZ.";
  check("vt1 item 5: a token of the earlier token program is refused in words that name both programs", [
    L.tokenCheckResult(b(DEF), earlierRefusal).error,
    L.earlierTokenRefusal({ ...earlierRefusal, name: null }).startsWith(L.short(b(DEF)) + " is a token of the earlier token program"),
    L.tokenCheckResult("x", { ok: false, error: L.NON_CANONICAL_TOKEN }).error,
    L.createRefusedLine("custom", said),
    L.createRefusedLine("custom", L.NON_CANONICAL_TOKEN),
  ], [said, true, L.NON_CANONICAL_TOKEN,
    "Create is off: " + said,
    "Create is off: Vest only accepts tokens made with the network's token program. Choose another token, or pay in LEZ."]);
  const assetChanged = qml.slice(qml.indexOf("onCAssetModeChanged:"), qml.indexOf("property string cTokenDef"));
  check("vt1 item 5: switching back to a typed token checks it again", [
    assetChanged.includes("customTokenCheck = null"),
    assetChanged.includes('if (cAssetMode === "custom" && customTokenField.text.trim() !== "") tokenCheckTimer.restart()'),
  ], [true, true]);

  // Item 6
  const T = 1000000;
  const unlocked = L.fromModule({ id: 9, kind: { type: "linear", start: T - 10, end: T - 1 }, total: "1000", claimed: "0" });
  const running = L.fromModule({ id: 10, kind: { type: "linear", start: T - 10, end: T + 10 }, total: "1000", claimed: "0" });
  const allSignalled = L.fromModule({ id: 11, kind: { type: "milestone", tranches: ["5", "5"] }, total: "10", claimed: "0", signalled: [true, true] });
  check("vt1 item 6: nothing to cancel once everything has unlocked (at the chain's time)", [
    L.nothingToCancel(unlocked, T), L.nothingToCancel(running, T), L.nothingToCancel(running, T + 10),
    L.nothingToCancel(allSignalled, T), L.nothingToCancel({ ...allSignalled, signalled: [true, false] }, T),
    L.nothingToCancel({ ...unlocked, cancelled: true }, T), L.nothingToCancel({ id: 1 }, T), L.nothingToCancel(null, T),
  ], [true, false, true, true, false, false, false, false]);
  check("vt1 item 6: Main.qml hides Cancel, says why, closes an open sheet and refuses at the last step", [
    qml.includes("managed.modelData.mine.cancel_authority && !Logic.nothingToCancel(managed.modelData, root.viewTime())"),
    qml.includes("text: Logic.nothingLockedLine(!!managed.modelData.mine.cancel_authority,"),
    qml.includes('!((sheet.kind === "cancel" || sheet.kind === "irrevocable") && Logic.nothingToCancel(freshSheet, viewTime()))'),
    between("function doGrave()", "function doSignal(").indexOf("Logic.nothingToCancel(") < between("function doGrave()", "function doSignal(").indexOf('namesWrite("cancel:"'),
  ], [true, true, true, true]);

  // Item 7
  check("vt1 item 7: after a LEZ claim the LEZ is in the account; tokens keep their words", [
    L.nextLine("claim", { native: true }),
    L.nextLine("claim", { native: true, isPrivate: true }),
    L.nextLine("claim", { native: true, toLabel: "bob" }),
    L.nextLine("claim", { native: false }),
    L.nextLine("claim", { toLabel: "" }),
  ], [
    "The LEZ is in your account. Come back when more unlocks.",
    "The LEZ is in your private account. Come back when more unlocks.",
    "The LEZ is in bob. Come back when more unlocks.",
    "The tokens are in your account. Come back when more unlocks.",
    "The tokens are in your account. Come back when more unlocks.",
  ]);
  check("vt1 item 7: Main.qml says which, for public and private claims", [
    qml.includes("isToken: !Logic.isNative(s.token),") && qml.includes("vestsOverTime: Logic.vestsOverTime(s),"),
    qml.includes("native: c.isToken === false"),
    qml.includes('Logic.nextLine("claim", { isPrivate: true, native: !isToken,'),
  ], [true, true, true]);

  // Item 8
  const BOB = "55".repeat(32);
  check("vt1 item 8: earlier schedules a scan finds are \"found\", not new", [
    L.newLine([{ creator: BOB, earlier: true }, { creator: BOB, earlier: true }], { [BOB]: "bob" }),
    L.newLine([{ creator: BOB }], { [BOB]: "bob" }),
    L.newLine([{ creator: BOB }, { creator: BOB, earlier: true }], { [BOB]: "bob" }),
    L.newLine([], {}),
  ], ["Found 2 earlier schedules from bob", "New: 1 schedule from bob", "New: 1 schedule from bob · Found 1 earlier schedule from bob", ""]);

  // Item 9
  const NOWC = 1795200000000;
  const soon = L.fromModule({ id: 12, kind: { type: "linear", start: NOWC - 1000, end: NOWC + 45000 }, total: "10", claimed: "0" });
  check("vt1 item 9: the countdown runs on this computer's clock between blocks, never past the event", [
    L.countdownTime(NOWC, 5000, 15000),
    L.countdownTime(NOWC, 5000, 4000),
    L.countdownTime(NOWC, 5000, 5000 + 3600000),
    L.countdownTime(0, 0, 777),
    /in 45 s\.$/.test(L.nextUnlockLive(soon, NOWC, NOWC).text),
    /in 35 s\.$/.test(L.nextUnlockLive(soon, NOWC, NOWC + 10000).text),
    /in 1 s\.$/.test(L.nextUnlockLive(soon, NOWC, NOWC + 90000).text),
    L.nextUnlockLive(soon, NOWC + 46000, NOWC + 47000).text,
  ], [NOWC + 10000, NOWC, NOWC + 300000, 777, true, true, true, "Fully unlocked — nothing left to unlock."]);
  check("vt1 item 9: Main.qml counts the Next line down with its 1 s tick", [
    qml.includes("Logic.nextUnlockLive(root.selected, root.viewTime(), root.countdownNow()).text"),
    qml.includes("function countdownNow() { return Logic.countdownTime(root.effectiveTime, root.effectiveTimeAt, root.tick) }"),
    (qml.match(/effectiveTimeAt = Date\.now\(\)/g) || []).length,
    (qml.match(/setChainTime\((n|l)\.time\)/g) || []).length,
    qml.slice(qml.indexOf("function setChainTime(t)"), qml.indexOf("function setChainTime(t)") + 200).includes("if (Number(t) === Number(effectiveTime)) return"),
  ], [true, true, 1, 2, true]);
}

// ── Vest 0.10.2: fixes from the 0.10.1 recheck (vt2) ───────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const between = (a, b) => qml.slice(qml.indexOf(a), qml.indexOf(b));

  // Item 3: the Next line's date is the person's own, like the form's.
  const inZone = (zone, f) => {
    const was = process.env.TZ;
    process.env.TZ = zone;
    try { return f(); } finally { if (was === undefined) delete process.env.TZ; else process.env.TZ = was; }
  };
  const END = Date.UTC(2026, 11, 11, 3, 22), AT = END - 45000;
  const ending = L.fromModule({ id: 7, kind: { type: "linear", start: END - DAY, end: END }, total: "10", claimed: "0" });
  check("vt2 item 3: \"Fully unlocked on\" names the local date (22:21 at UTC−5 is still 2026-12-10)", [
    inZone("America/New_York", () => L.nextUnlock(ending, AT).text),
    inZone("America/New_York", () => L.dateText(END)),
    inZone("UTC", () => L.dateText(END)),
    inZone("Asia/Tokyo", () => L.dateText(Date.UTC(2026, 11, 10, 20, 0))),
  ], ["Fully unlocked on 2026-12-10 — in 45 s.", "2026-12-10", "2026-12-11", "2026-12-11"]);

  // Item 4: a code of another kind of account.
  const raw = "backend data is corrupt: not a vesting schedule: Unexpected variant tag: 201";
  check("vt2 item 4: a wrong schedule code says so in plain words, without the raw decode error", [
    L.importProblem("3AZ2rjYYxxxxxxxxxxxxxxxxxxxxxxxxxxxABds1", raw),
    L.importProblem("3AZ2rjYY", "Backend data is corrupt: not a vesting schedule: Unexpected variant tag: 201"),
    /corrupt|variant|201/.test(L.importProblem("x", raw)),
    L.importWrongKind(raw), L.importWrongKind("x is not a schedule of this Vest program"), L.importWrongKind(""),
    L.importProblem("BawxwquWtPEVcrwSFftD6jS3XFxZNv4qYrV8pkyo9mu7", "BawxwquWtPEVcrwSFftD6jS3XFxZNv4qYrV8pkyo9mu7 is not a schedule of this Vest program").startsWith("That address isn't a Vest schedule."),
  ], [L.NOT_A_VEST_SCHEDULE, L.NOT_A_VEST_SCHEDULE, false, true, false, false, true]);
  const importBlock = between("function doImport()", "// ── Claiming");
  check("vt2 item 4: Main.qml logs the raw error and keeps it out of the Detail row", [
    importBlock.indexOf("Logic.importWrongKind(r.error)") > 0,
    importBlock.indexOf("console.log(") > importBlock.indexOf("Logic.importWrongKind(r.error)"),
    importBlock.indexOf('lastDetail = ""', importBlock.indexOf("console.log(")) < importBlock.indexOf("say(Logic.importProblem(importField.text, r.error), true)"),
  ], [true, true, true]);

  // Item 6: Make it permanent is hidden on a fully unlocked schedule, with one line saying why.
  check("vt2 item 6: one line for whichever button is hidden", [
    L.nothingLockedLine(true, true), L.nothingLockedLine(true, false), L.nothingLockedLine(false, true), L.nothingLockedLine(false, false),
  ], [L.NOTHING_LOCKED, L.NOTHING_TO_CANCEL, L.NOTHING_TO_MAKE_PERMANENT, ""]);
  const permBlock = between('objectName: "vest.makePermanent-"', 'label: "Make it permanent"; busyLabel');
  const graveBlock = between("function doGrave()", "function doSignal(");
  check("vt2 item 6: Main.qml hides Make it permanent, closes an open sheet, refuses at the last step", [
    permBlock.includes("&& !Logic.nothingToCancel(managed.modelData, root.viewTime())"),
    graveBlock.indexOf("Logic.nothingToCancel(") < graveBlock.indexOf('namesWrite("irrevocable:"'),
    graveBlock.includes('say(k === "cancel" ? Logic.NOTHING_TO_CANCEL : Logic.NOTHING_TO_MAKE_PERMANENT)'),
    between("function askGrave(", "function doGrave()").includes("readChain()") && !between("function askGrave(", "function doGrave()").includes('if (kind === "cancel") readChain()'),
  ], [true, true, true, true]);

  // Item 7 (updated by Job L #4): the headline always reports the current deployment's progress and
  // count; an earlier deployment is a second, smaller line only while it is still scanning.
  const earlierScan = { done: false, from_block: 12897, to_block: 12897, tip: 12897, known: 200, own_known: 200, earlier: [{ program: "H4", from_block: 5000, to_block: 6200, floor: 2690, done: false, known: 0 }] };
  check("vt2 item 7 / Job L #4: headline stays on current Vest; earlier Vest has its own second line only while scanning", [
    L.scanWaitLine(earlierScan),
    L.scanLine(earlierScan),
    L.earlierScanLine(earlierScan),
    L.earlierScanLine({ ...earlierScan, earlier: [{ from_block: null, to_block: null, done: false }] }),
    L.scanWaitLine({ ...earlierScan, to_block: 9000 }),
    L.earlierScanLine({ ...earlierScan, earlier: [{ to_block: 12897, done: true }] }),
    L.scanLine({ ...earlierScan, done: true }),
    L.earlierScanLine({ ...earlierScan, done: true }),
    L.scanWaitLine({ done: false, from_block: 0, to_block: 12000, tip: 345678 }),
  ], [
    "Up to block 12,897 of 12,897 · 200 found",
    "Up to block 12,897 of 12,897 · 200 found",
    "Earlier Vest: up to block 6,200 of 12,897 · 0 found",
    "Earlier Vest: looking for schedules on the chain…",
    "Up to block 9,000 of 12,897 · 200 found",
    "",
    "",
    "",
    "Up to block 12,000 of 345,678 · 0 found",
  ]);

  // Item 5: every Copy says it copied next to the link pressed, not at the page's bottom.
  check("vt2 item 5: a Copy link names what it copied once pressed", [
    L.copyLinkText("Copy program", "Program", true), L.copyLinkText("Copy program", "Program", false), L.copyLinkText("Copy", "", true),
  ], ["Program copied", "Copy program", "Text copied"]);
  const copyFn = between("function copy(text, key)", "/// The person has seen the guide");
  const netBlock = between('objectName: "vest.networkDetails"', 'objectName: "vest.saveNetworkButton"');
  const copyLinks = qml.match(/onPressed: root\.copy\([^\n]*/g) || [];
  check("vt2 item 5: Main.qml copies without the page-bottom line; every Copy link shows its own state", [
    copyFn.includes("say("), copyFn.includes("resultAt"), copyFn.includes("copiedKey = key"),
    copyLinks.length,
    (qml.match(/text: Logic\.copyLinkText\(/g) || []).length,
    netBlock.includes('Logic.copyLinkText("Copy program", "Program", root.copiedKey === "earlier:" + earlierVest.modelData.program)'),
    netBlock.includes('Logic.copyLinkText("Copy token program", "Token program", root.copiedKey === "earlierToken:" + earlierVest.modelData.token_program)'),
    between("onTabChanged: {", "/// Re-open Names Wallet").includes('copiedKey = ""'),
  ], [false, false, true, 20, 20, true, true, true]);

  // Item 1: a send's result stays across a tab switch until another action or Close.
  check("vt2 item 1: claim, manage (cancel, permanent, milestone), create and transfer results are kept; a refusal before sending isn't", [
    ["claim", "manage", "create", "transfer"].map((at) => L.resultKept(at, false, false, true)),
    ["", "settings", "import", null, undefined].map((at) => L.resultKept(at, false, false, true)),
    ["claim", "create"].map((at) => L.resultKept(at, true, false, false)),
    ["claim", "manage", "create", "transfer"].map((at) => L.resultKept(at, true, true, true)),
    L.resultKept("settings", true, true, true),
  ], [[true, true, true, true], [false, false, false, false, false], [false, false], [true, true, true, true], false]);
  const tabBlock = between("onTabChanged: {", "/// Re-open Names Wallet");
  const pickBlock = between("function pickWorkingDest()", "function readTokenHoldings()");
  const pageBlock = between('objectName: "vest.pageResult"', "// ── Parts of this screen");
  check("vt2 item 1: Main.qml keeps a send's result on a tab switch, and only the person's own picks drop it", [
    tabBlock.includes("if (!autoTabSwitching && !Logic.resultKept(resultAt, resultBad, failedAction !== null, resultSent)) {"),
    tabBlock.includes("function closeResult()"),
    qml.slice(qml.indexOf("onClaimDestChanged:"), qml.indexOf("onClaimDestChanged:") + 80).includes("if (autoPick) return"),
    qml.slice(qml.indexOf("onRecipientIdChanged:"), qml.indexOf("onRecipientIdChanged:") + 120).includes('!autoPick && (resultAt === "claim" || resultAt === "transfer")'),
    (pickBlock.match(/pickQuietly\(function\(\) \{ claimDest = /g) || []).length,
    (pickBlock.match(/[^.]claimDest = /g) || []).length - (pickBlock.match(/\{ claimDest = /g) || []).length,
    qml.includes("pickQuietly(function() { recipientId = recipientSchedules.length ? recipientSchedules[0].id : null })"),
    pageBlock.includes("Logic.pageResultActive({"),
    qml.includes('objectName: rl.active ? "vest.resultCloseLink" : ""'),
    qml.includes("readonly property bool closable: Logic.resultKept(root.resultAt, root.resultBad, root.failedAction !== null, root.resultSent) && root.resultLine !== \"\" && !root.busy"),
  ], [true, true, true, true, 2, 0, true, true, true, true]);

  // Item 2: the chain's time is read every minute while a schedule on screen still unlocks.
  const T2 = 1795200000000;
  const ahead = L.fromModule({ id: 20, kind: { type: "cliff-linear", start: T2 - 1000, cliff: T2 + 60000, end: T2 + 120000 }, total: "10", claimed: "0" });
  const pastAll = L.fromModule({ id: 21, kind: { type: "linear", start: T2 - 2000, end: T2 - 1000 }, total: "10", claimed: "0" });
  const mile = L.fromModule({ id: 22, kind: { type: "milestone", tranches: ["5", "5"] }, total: "10", claimed: "0", signalled: [false, false] });
  check("vt2 item 2: the next dated moment, whether one is ahead, and whether a read passed one", [
    L.nextDatedEvent(ahead, T2), L.nextDatedEvent(ahead, T2 + 60000), L.nextDatedEvent(ahead, T2 + 120000),
    L.nextDatedEvent(pastAll, T2), L.nextDatedEvent(mile, T2), L.nextDatedEvent({ ...ahead, cancelled: true }, T2),
    L.anyUnlocking([pastAll, mile], T2), L.anyUnlocking([pastAll, ahead], T2), L.anyUnlocking([], T2), L.anyUnlocking(null, T2),
    L.unlockPassed([ahead], T2, T2 + 59000), L.unlockPassed([ahead], T2, T2 + 60000), L.unlockPassed([ahead], 0, T2 + 60000), L.unlockPassed([ahead], T2, T2),
  ], [T2 + 60000, T2 + 120000, 0, 0, 0, 0, false, true, false, false, false, true, false, false]);
  const clockBlock = between("readonly property var timedSchedules", "function findById(");
  check("vt2 item 2: Main.qml reads `now` every 60 s only while connected, visible and something unlocks", [
    clockBlock.includes('readonly property var timedSchedules: tab === "pay" ? mySchedules : shownSchedules'),
    clockBlock.includes("readonly property bool clockWanted: chainOpen && appShown && Logic.anyUnlocking(timedSchedules, viewTime())"),
    clockBlock.includes("root.visible && Qt.application.state !== Qt.ApplicationHidden"),
    clockBlock.includes("Timer { id: clockTimer; interval: 60000; repeat: true; running: root.clockWanted; onTriggered: root.readClock(true) }"),
    clockBlock.includes("if (refresh && Logic.unlockPassed(root.timedSchedules, before, n.time)) readChain()"),
    (qml.match(/call\("now"/g) || []).length,
  ], [true, true, true, true, true, 1]);
}

// ── 0.10.3: token decimals and symbols (vt3: TKNA has 18 decimals) ────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const E18 = "1000000000000000000";
  check("0.10.3: toBase and fromBase at 18 decimals: 1.5, 100, the smallest unit, too many decimals refused", [
    L.toBase("1.5", 18), L.toBase("100", 18), L.toBase("0.000000000000000001", 18), L.toBase("1,000.25", 18),
    L.toBase("1.0000000000000000001", 18), L.toBase("0", 18), L.toBase("1,5", 18),
    L.fromBase("1500000000000000000", 18), L.fromBase("100" + E18.slice(1), 18), L.fromBase("1", 18),
    L.fromBase("1234567" + E18.slice(1), 18), L.fromBase("0", 18), L.fromBase("1000000", 0),
    L.fromBase(L.toBase("98765.4321", 18), 18),
  ], [
    "1500000000000000000", "100000000000000000000", "1", "1000250000000000000000",
    "", "", "",
    "1.5", "100", "0.000000000000000001",
    "1,234,567", "0", "1,000,000",
    "98,765.4321",
  ]);
  check("0.10.3: lezText is fromBase plus LEZ, unchanged", [L.lezText("1500", 0), L.lezText("94138000", 9), L.lezText("1000000000", 9)], ["1,500 LEZ", "0.094138 LEZ", "1 LEZ"]);

  const TKNA = { symbol: "TKNA", name: "Token A", decimals: 18, balance: "100" + E18.slice(1) };
  const ACME = { symbol: null, name: "Acme", decimals: null, balance: "1000" };
  check("0.10.3: tokenInfo, tokenUnit and tokenAmountOf: a listed token by its symbol in whole tokens, another in base units", [
    L.tokenInfo(TKNA), L.tokenInfo(ACME), L.tokenInfo({ symbol: "LEZ", decimals: 18 }), L.tokenInfo({ token_name: "TKNA", symbol: "TKNA", decimals: 18 }),
    L.tokenUnit(L.tokenInfo(TKNA)), L.tokenUnit(L.tokenInfo(ACME)), L.tokenUnit(null),
    L.tokenAmountOf(TKNA.balance, TKNA), L.tokenAmountOf("1500000000000000000", TKNA), L.tokenAmountOf("1000", ACME), L.tokenAmountOf("7", {}),
    L.tokenUnitLabel(TKNA), L.tokenAmountHint("TKNA", 18), L.tokenAmountHint("base units of Acme", 0),
    L.decimalsOf(18), L.decimalsOf("18"), L.decimalsOf(39), L.decimalsOf(1.5), L.decimalsOf(undefined),
  ], [
    { listed: true, decimalsKnown: true, symbol: "TKNA", name: "TKNA", decimals: 18 }, { listed: false, decimalsKnown: false, symbol: "", name: "Acme", decimals: 0 },
    { listed: false, decimalsKnown: false, symbol: "", name: "", decimals: 0 }, { listed: true, decimalsKnown: true, symbol: "TKNA", name: "TKNA", decimals: 18 },
    "TKNA", "base units of Acme", "base units",
    "100 TKNA", "1.5 TKNA", "1,000 base units of Acme", "7 base units",
    "TKNA", "TKNA, e.g. 1.5", "base units of Acme, e.g. 1000",
    18, 18, 0, 0, 0,
  ]);
  check("0.10.3: token amounts typed in whole tokens; more decimals than the token has refused in plain words", [
    L.tokenAmountProblem("1.5", "Amount", "TKNA", 18),
    L.tokenAmountProblem("100", "Amount", "TKNA", 18),
    L.tokenAmountProblem("1.0000000000000000001", "Amount", "TKNA", 18),
    L.tokenAmountProblem("0.5", "Amount", "VESTTEST", 0),
    L.tokenAmountProblem("1,5", "Amount", "TKNA", 18),
    L.tokenAmountProblem("0", "Milestone 1", "TKNA", 18),
    L.tokenAmountProblem("0.000", "Amount", "TKNA", 18),
    L.tokenAmountProblem("", "Amount", "TKNA", 18),
    L.tokenAmountProblem("abc", "Amount", "TKNA", 18),
    L.shortOfTokenFunds("100" + E18.slice(1), "150" + E18.slice(1), null, "TKNA", 18),
  ], [
    "", "",
    "Amount: TKNA has at most 18 decimal places. Use fewer digits after the dot.",
    "Token amounts come in whole units: 1000, not 0.5.",
    "Amount: use a dot for decimals (1.5, not 1,5).",
    "Milestone 1 must be more than 0 TKNA.",
    "Amount must be more than 0 TKNA.",
    "Amount: enter how many TKNA.",
    "Amount: enter an amount of TKNA, for example 1.5.",
    "This schedule needs 150 TKNA, and the paying account holds 100 TKNA. Lower the amount, or add more TKNA to the account first.",
  ]);

  const DEF = "HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb";
  const checked = L.tokenCheckResult(DEF, { ok: true, definition: DEF, name: "Token A", symbol: "TKNA", decimals: 18 });
  check("0.10.3: Create's token: from the holding, else the typed address's check once it answered (null before)", [
    checked,
    L.createTokenInfo(TKNA, null, ""),
    L.createTokenInfo(null, checked, DEF),
    L.createTokenInfo(null, checked, DEF + "x"),
    L.createTokenInfo(null, { text: DEF, checking: true, ok: false }, DEF),
    L.createTokenInfo(null, null, DEF),
    L.tokenCheckLine(checked),
  ], [
    { text: DEF, checking: false, ok: true, error: "", name: "TKNA", symbol: "TKNA", decimals: 18 },
    { listed: true, decimalsKnown: true, symbol: "TKNA", name: "TKNA", decimals: 18 },
    { listed: true, decimalsKnown: true, symbol: "TKNA", name: "TKNA", decimals: 18 },
    null, null, null,
    "Token: TKNA",
  ]);

  // A TKNA schedule as the module 0.9.2 sends it: token_name is the symbol, amounts ready.
  const BEN = "22".repeat(32), TOK = "04".repeat(32);
  const row = L.fromModule({ id: 9, chain_id: 9, beneficiary: BEN, token: TOK, token_base58: L.base58Of(TOK), token_name: "TKNA", symbol: "TKNA", decimals: 18,
    total: "100" + E18.slice(1), total_display: "100 TKNA", claimed: "0", claimable: "0", claimable_display: "0 TKNA", locked: "100" + E18.slice(1),
    kind: { type: "linear", start: NOW + DAY, end: NOW + 10 * DAY }, mine: { beneficiary: true } });
  check("0.10.3: the descriptions say whole TKNA: list row, title, Names' create summary, claim card", [
    row.tokenLabel, L.rowState(row), L.scheduleTitle(row), L.scheduleTokenName(row),
    L.rowState({ ...row, claimable_display: "" }),
    L.createSummary({ summary: "Create a Vest schedule (AbCdEf…wxyz): 100 TKNA from this account, vesting to 4J7b", amount_display: "100 TKNA", schedule_address: "AbCdEfGh1234567890wxyz", beneficiary_base58: L.base58Of(BEN) }, "alice"),
    L.createSummary({ summary: "Create a Vest schedule (AbCdEf…wxyz): 100 TKNA from this account, vesting to 4J7b", amount_display: "100 TKNA" }, ""),
    L.holdingSetupOffer({ token_name: "TKNA", token_base58: DEF }).title,
  ], [
    "TKNA", "0 TKNA to claim", "Schedule 9 · evenly · 100 TKNA", "TKNA",
    "0 TKNA to claim",
    "Create a Vest schedule (AbCdEf…wxyz): 100 TKNA from this account, to alice (" + L.short(L.base58Of(BEN)) + ")",
    "Create a Vest schedule (AbCdEf…wxyz): 100 TKNA from this account, vesting to 4J7b",
    "Set up your TKNA holding first?",
  ]);

  // vt3 small items.
  const OTHER = "33".repeat(32), OTOK = "63".repeat(32);
  const h = (acct, def, extra) => ({ account: acct, account_base58: L.base58Of(acct), definition: L.base58Of(def), definition_hex: def, balance: "5", ...extra });
  const own = L.short(L.base58Of(BEN));
  check("0.10.3: ownDestinationDetail names the token's holding account or setup state without offering another account", [
    L.ownDestinationDetail(row, [], true, false, {}),
    L.ownDestinationDetail(row, [h(BEN, TOK, { symbol: "TKNA", decimals: 18 })], true, false, {}),
    L.ownDestinationDetail(row, [h(OTHER, TOK, { symbol: "TKNA", decimals: 18 })], true, false, {}),
    L.ownDestinationDetail(row, [h(BEN, OTOK, { name: "Other" })], true, false, {}),
    L.ownDestinationDetail(row, [h(BEN, OTOK, { name: "Other" })], true, false, {}, [], "names", false),
    L.ownDestinationDetail(row, [], false, false, {}),
    L.ownDestinationDetail(row, [], true, true, {}),
    L.ownDestinationDetail(L.fromModule({ id: 1, beneficiary: BEN, token: "LEZ" }), [], true, false, {}),
    L.claimDestinations(row, [{ id: OTHER, base58: L.base58Of(OTHER) }], [], true, false, {}),
  ], [
    "Fixed TKNA account · set up on first claim",
    own + " · holds 0.000000000000000005 TKNA",
    L.short(L.base58Of(OTHER)) + " · holds 0.000000000000000005 TKNA",
    "Fixed TKNA account · set up on first claim",
    own + " · holds 5 base units of Other",
    "Checking…", "Needs Names Wallet 0.21.0", own,
    [],
  ]);
  check("0.10.3: after a holding set-up lands, and when a claim takes the rest", [
    L.setupDoneLine("4J7bxx…abcd", "TKNA"),
    L.nextLine("claim", { allClaimed: true }),
    L.nextLine("claim", { isPrivate: true, allClaimed: true, native: true }),
    L.nextLine("claim", { next: "in 3 days" }),
    L.claimTakesTheRest({ total: "10", claimed: "4", locked: "0" }),
    L.claimTakesTheRest({ total: "10", claimed: "4", locked: "6" }),
    L.claimTakesTheRest({ total: "10", claimed: "4", cancelled: true }),
    L.claimTakesTheRest({ total: "10", claimed: "4" }),
    L.claimTakesTheRest(null),
  ], [
    "Set up: 4J7bxx…abcd can now receive TKNA.",
    "The tokens are in your account. Everything is claimed.",
    "The LEZ is in your private account. Everything is claimed.",
    "The tokens are in your account. Come back when more unlocks (in 3 days).",
    true, false, true, false, false,
  ]);
  check("0.10.3: Main.qml reads the token's decimals for Create and wires the small items", [
    qml.includes("return Logic.toBase(text, root.isTokenCreate ? root.activeTokenDecimals : root.nativeDecimals)"),
    qml.includes("Logic.createTokenInfo(selectedPayToken || selectedHolding, customTokenCheck, customTokenField.text)"),
    qml.includes("if (root.activeToken === null) { say(Logic.TOKEN_NOT_CHECKED, true); return }"),
    qml.includes('Logic.tokenAmountProblem(amountField.text, "Amount", tokUnit, root.activeTokenDecimals)'),
    qml.includes("Logic.tokenPayerStatus("),
    qml.includes("return Logic.toBase(t, root.activeTokenDecimals)"),
    (qml.match(/toBase\([^)]*, 0\)/g) || []).length,
    qml.includes("detail: Logic.ownDestinationDetail(root.selected, root.effectiveSelectedHoldings, root.effectiveSelectedLoaded, root.publicTokenClaimBlocked, root.names, root.addedTokens, root.activeSigner, root.ataConfigured, root.walletSendJob, root.selectedDestAccountHint)"),
    qml.includes("line: Logic.setupDoneLine(c.needsAtaSetup && c.ataAccount ? Logic.short(c.ataAccount) : Logic.labelled(c.destAccount, root.names), token)"),
    qml.indexOf('objectName: "vest.setupDoneLine"') >= 0 && qml.indexOf('objectName: "vest.setupDoneLine"') < qml.indexOf("id: claimSheet"),
    qml.includes("allClaimed: Logic.claimTakesTheRest(s),"),
    qml.includes("allClaimed: !!c.allClaimed"),
    qml.includes('allClaimed: pa.kind === "claim" && Logic.isFullyClaimed(afterPending)'),
    qml.includes("onConfirmChanged: if (confirm === null) setupDone = null"),
    qml.includes("root.confirm = null") && qml.includes("root.setupDone = {"),
  ], [true, true, true, true, true, true, 0, true, true, true, true, true, true, true, true]);

  // The profile's tokens: the same list in the SDK profile, the module's built-in copy and the
  // web viewer's profile.
  const prof = (rel) => JSON.parse(readFileSync(new URL(rel, import.meta.url), "utf8"));
  const sdk = readFileSync(new URL("../networks/lez-testnet.json", import.meta.url), "utf8");
  const mod = readFileSync(new URL("./module/core/network/lez-testnet.json", import.meta.url), "utf8");
  const web = prof("../web/viewer/network.json");
  check("0.10.3: the profiles list the same tokens (the two lez-testnet.json copies are identical)", [
    sdk === mod,
    JSON.stringify(web.tokens) === JSON.stringify(JSON.parse(sdk).tokens),
    JSON.parse(sdk).tokens.map((t) => [t.symbol, t.definitionId, t.decimals]),
  ], [true, true, [
    ["TKNA", "HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb", 18],
    ["TKNB", "88Zf33VCtg8PGFwgEbdWWtLUcPeb5K5tSz7voB5HmRs9", 18],
    ["COLLATERAL", "FRWmosWX4dgKNio1cK4LD1s2D6GU1qMfyMkFRMMtgvhg", 18],
    ["VESTTEST", "A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm", 0],
    ["Names", "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk", 0],
  ]]);
}

// ── Vest 0.10.4: the payout box never sends partial input ─────────────────────────────
{
  const FULL = "FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z"; // 32 bytes
  check("base58Length: a whole account is 32 bytes, its start is not, junk is -1", [
    L.base58Length(FULL), L.base58Length(FULL.slice(0, 40)), L.base58Length(FULL.slice(0, 34)),
    L.base58Length("11111111111111111111111111111111"), L.base58Length("0OIl"), L.base58Length(""),
  ], [32, 30, 25, 32, -1, -1]);
  check("base58Length agrees with base58Of for 64-hex accounts", [
    L.base58Length(L.base58Of("00".repeat(32))), L.base58Length(L.base58Of("ff".repeat(32))), L.base58Length(L.base58Of("0a".repeat(32))),
  ], [32, 32, 32]);
  check("payeeLookupNow while typing: only a complete address", [
    L.payeeLookupNow(FULL, "typing"), L.payeeLookupNow("Public/" + FULL, "typing"), L.payeeLookupNow("ab".repeat(32), "typing"),
    L.payeeLookupNow(FULL.slice(0, 40), "typing"), L.payeeLookupNow(FULL.slice(0, 33), "typing"),
    L.payeeLookupNow("alice", "typing"), L.payeeLookupNow("ali", "typing"), L.payeeLookupNow("a", "typing"),
    L.payeeLookupNow("", "typing"), L.payeeLookupNow("  ", "typing"), L.payeeLookupNow("not a name!", "typing"),
  ], [true, true, true, false, false, false, false, false, false, false, false]);
  check("payeeLookupNow on Enter or leaving the box: a whole name or a complete address, never junk or a part of an address", [
    L.payeeLookupNow("alice", "done"), L.payeeLookupNow(" alice ", "done"), L.payeeLookupNow(FULL, "done"),
    L.payeeLookupNow(FULL.slice(0, 40), "done"), L.payeeLookupNow("not a name!", "done"), L.payeeLookupNow("", "done"),
  ], [true, true, true, false, false, false]);
  // Typing "alice" key by key sends nothing; only Enter (or leaving the box) asks, once.
  const typed = ["a", "al", "ali", "alic", "alice"];
  check("no request per keystroke: typing a name asks nothing", typed.filter((t) => L.payeeLookupNow(t, "typing")).length, 0);
  // An address is read on this computer (the module parses it; no network). Base58 has no
  // checksum, so the last two lengths of a 44-character id both decode to 32 bytes; nothing
  // shorter is ever asked, so no start of an address is taken for a name and sent.
  check("no request per keystroke: typing an address asks nothing until it is 32 bytes long",
    Array.from({ length: FULL.length }, (_, i) => FULL.slice(0, i + 1)).filter((t) => L.payeeLookupNow(t, "typing")), [FULL.slice(0, 43), FULL]);
  check("the pause before an address is looked up is longer than the old 700 ms", L.PAYEE_PAUSE_MS >= 1000, true);
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const field = readFileSync(new URL("./qml/kit/Field.qml", import.meta.url), "utf8");
  check("Main.qml: the payout box asks only through payeeLookupNow, on a pause, Enter or leaving the box", [
    /function checkPayee\(when\)[\s\S]{0,400}if \(!Logic\.payeeLookupNow\(t, when\)\) return/.test(qml),
    qml.includes('Timer { id: payeeTimer; interval: Logic.PAYEE_PAUSE_MS; onTriggered: root.checkPayee("typing") }'),
    qml.includes('onAccepted: { payeeTimer.stop(); root.checkPayee("done") }'),
    qml.includes('onEditingFinished: { payeeTimer.stop(); root.checkPayee("done") }'),
    (qml.match(/checkPayee\(\)/g) || []).length,
    field.includes("signal editingFinished()") && field.includes("onEditingFinished: field.editingFinished()"),
  ], [true, true, true, true, 0, true]);
}

// ── Vest 0.10.5: Names Wallet is told which account signs (prefer, Names 0.22) ─────────
{
  const FULL = "FLBC4VrQ12UDpbG2ArnRgcwrZTz5cabKbT9oY1M7BE2Z"; // 32 bytes
  const PUB = "Public/" + FULL;
  check("callOptions: a public 32-byte base58 account is the prefer", [L.callOptions(PUB), L.callOptions("  " + PUB + " ")], [{ prefer: PUB }, { prefer: PUB }]);
  check("callOptions: private, hex, bare, short, junk and empty are left out (Names would refuse the call)", [
    L.callOptions("Private/" + FULL), L.callOptions("Public/" + "ab".repeat(32)), L.callOptions(FULL),
    L.callOptions("Public/" + FULL.slice(0, 40)), L.callOptions("Public/0OIl"), L.callOptions(""), L.callOptions(null), L.callOptions(undefined),
  ], [{}, {}, {}, {}, {}, {}, {}, {}]);

  // The Names Wallet SDK copy is Names' own (names-swap-tokens d7ee6977): proposeCall takes options.prefer.
  const sdkFor = (features) => {
    const seen = [];
    const w = SDK.create({
      call: (mod, method, args, cb) => { seen.push([method, args]); cb(JSON.stringify({ success: true, value: { request: "r1", state: "pending" } })); return true; },
      later: () => {},
      open: () => {},
    });
    w.current = { module: "names", display_name: "Names", app: "names_ui", sdk_version: "1.1" };
    w.features = features;
    return { w, seen };
  };
  const prop = (features, options) => {
    const x = sdkFor(features);
    x.w.proposeCall("Prog", "[]", "00", "Claim", {}, options);
    return x.seen;
  };
  check("prefer is sent with propose_call_with when Names has call_prefer", prop(["call_prefer"], L.callOptions(PUB)),
    [["propose_call_with", ["Prog", "[]", "00", "Claim", JSON.stringify({ prefer: PUB })]]]);
  check("without call_prefer (Names before 0.22) the call is propose_call, as before", prop(["sent_state"], L.callOptions(PUB)),
    [["propose_call", ["Prog", "[]", "00", "Claim"]]]);
  check("a private account is never sent as prefer: propose_call even with call_prefer", prop(["call_prefer"], L.callOptions("Private/" + FULL)),
    [["propose_call", ["Prog", "[]", "00", "Claim"]]]);
  check("no account known: propose_call", prop(["call_prefer"], L.callOptions("")), [["propose_call", ["Prog", "[]", "00", "Claim"]]]);

  // Main.qml: each public proposeCall names its signer; the private claim is untouched.
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const between = (from, to) => qml.slice(qml.indexOf(from), qml.indexOf(to, qml.indexOf(from)));
  const setup = between("function setupHolding()", "function confirmClaim()");
  const claim = between("function confirmClaim()", "function cancelClaim()");
  const write = between("function namesWrite(", "// ── ");
  check("Main.qml: the holding set-up prefers its owner (the claim's destination), the claim its beneficiary, every other change the module's caller", [
    /var prefer = c\.needsAtaSetup \? c\.names\.caller : c\.names\.to[\s\S]*wallet\.proposeCall\(c\.setup\.program[\s\S]*\}, Logic\.callOptions\(prefer\)\)\s*\}\s*$/.test(setup),
    /wallet\.proposeCall\(c\.names\.program[\s\S]*\}, Logic\.callOptions\(c\.names\.caller\)\)\s*\}\s*$/.test(claim),
    /wallet\.proposeCall\(r\.program[\s\S]*\}, Logic\.callOptions\(r\.caller\)\)\s*\}, 120000\)/.test(write),
    (qml.match(/wallet\.proposeCall\(/g) || []).length,
    (qml.match(/Logic\.callOptions\(/g) || []).length,
    /proposePrivateCall\([^\n]*callOptions/.test(qml),
  ], [true, true, true, 4, 4, false]);
}

// ── Vest 0.10.6: journey review fixes ──────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const between = (from, to) => qml.slice(qml.indexOf(from), qml.indexOf(to, qml.indexOf(from)));
  const tx = "c6d0f1abcdef0123456789abcdef0123456789abcdef0123456789abcdef3e3a";

  // Item 1: writeProgress words for running and sent-waiting, null while pending; namesWrite wires update.
  check("0.10.6 item 1: writeProgress returns wording for running and sent-waiting, null for pending", [
    L.writeProgress({ state: "pending" }, "the new schedule"),
    L.writeProgress({ state: "running" }, "the new schedule"),
    L.writeProgress({ state: "running" }, ""),
    L.writeProgress({ state: "sent" }, "the cancel"),
    L.writeProgress({ state: "sent", tx }, "the cancel"),
    L.writeProgress(null, "the transfer"),
  ], [
    null,
    { line: "Names Wallet is sending the new schedule…", next: "" },
    { line: "Names Wallet is sending the request…", next: "" },
    { line: "Sent · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.", next: "Vest keeps checking and shows the result here." },
    { line: "Sent · transaction c6d0f1…3e3a · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.", next: "Vest keeps checking and shows the result here." },
    null,
  ]);
  const writeBlock = between("function namesWrite(", "function checkPayee(");
  check("0.10.6 item 1: namesWrite handles update without re-saying on unchanged state and keeps busy on", [
    writeBlock.includes("update: function(v)"),
    writeBlock.includes("if (key === lastProgressKey) return"),
    writeBlock.includes("Logic.writeProgress(v, thing)"),
    !writeBlock.slice(writeBlock.indexOf("update: function(v)"), writeBlock.indexOf("done: function(v)")).includes("busy = false"),
  ], [true, true, true, true]);

  // Item 2: sendFailedLine does not guess the cause on "the wallet couldn't send it".
  const hidden = L.sendFailedLine({ state: "failed", error: "the wallet couldn't send it" }, "the claim");
  check("0.10.6 item 2: sendFailedLine stops after Names Wallet's notice/Activity page without guessing a fee cause", [
    hidden,
    hidden.includes("Often"),
    hidden.includes("Nothing was sent"),
  ], [
    "Names Wallet couldn't send the claim. It says why in Names Wallet (its notice and its Activity page).",
    false,
    false,
  ]);

  // Item 3: resultKept drops non-send lines (cancelClaim, rejected, cancelled, expired) on tab switch.
  check("0.10.6 item 3: resultKept keeps only sent results and send failures; cancelClaim/rejected/cancelled/expired clear on tab switch", [
    L.resultKept("claim", false, false, false),
    L.resultKept("manage", false, false, false),
    L.resultKept("create", false, false, false),
    L.resultKept("transfer", false, false, false),
    L.resultKept("claim", false, false, true),
    L.resultKept("manage", false, false, true),
    L.resultKept("create", true, true, true),
    L.resultKept("claim", true, false, true),
    L.resultKept("claim", true, false, false),
  ], [false, false, false, false, true, true, true, true, false]);
  const cancelBlock = between("function cancelClaim()", "function withdrawClaim()");
  check("0.10.6 item 3: cancelClaim leaves resultSent off when nothing was sent", [
    qml.includes("property bool resultSent: false"),
    cancelBlock.includes("if (setupSent) say(msg, false, \"\", false, setupTx, true)") && cancelBlock.includes("else say(msg)"),
  ], [true, true]);

  // Item 4 (updated by Job L #5): Choice label wraps cleanly at every width without eliding amount/payer.
  const choiceBlock = between("component Choice: Rectangle", "component ChoiceInline");
  const choiceLabelBlock = choiceBlock.slice(choiceBlock.indexOf("text: choice.label"), choiceBlock.indexOf('objectName: "vest.choiceMark"'));
  check("0.10.6 item 4 / Job L #5: Choice label wraps at every width without cutting off amount and payer", [
    choiceLabelBlock.includes("wrapMode: Text.WrapAtWordBoundaryOrAnywhere"),
    choiceLabelBlock.includes("elide: Text.ElideNone"),
    !choiceLabelBlock.includes("Text.ElideRight"),
    !choiceLabelBlock.includes("Text.NoWrap"),
  ], [true, true, true, true]);

  // Item 5: milestone removal runs on root (removeTranche) and updates trancheCount last.
  const rmFn = between("function removeTranche(", "function amountOf(");
  check("0.10.6 item 5: removeTranche runs on root and sets trancheCount after trancheEdits and clearCreateError", [
    qml.includes('objectName: "vest.removeMilestone-" + index; look: root.look; visible: root.trancheCount > 1; text: "Remove"; onPressed: root.removeTranche(index)'),
    rmFn.indexOf("trancheEdits += 1") > 0,
    rmFn.indexOf("clearCreateError()") > rmFn.indexOf("trancheEdits += 1"),
    rmFn.indexOf("trancheCount = cTranches.length") > rmFn.indexOf("clearCreateError()"),
  ], [true, true, true, true]);
}

// ── Vest 0.11.0: read-only mode + signer picker (Names Wallet or LEZ wallet folder) ─────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const logicSrc = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");
  const rustLib = readFileSync(new URL("./module/rust-lib/src/lib.rs", import.meta.url), "utf8");
  const renderPy = readFileSync(new URL("./tools/render.py", import.meta.url), "utf8");
  const fieldQml = readFileSync(new URL("./qml/kit/Field.qml", import.meta.url), "utf8");
  const coreCargo = readFileSync(new URL("./module/core/Cargo.toml", import.meta.url), "utf8");
  const rustCargo = readFileSync(new URL("./module/rust-lib/Cargo.toml", import.meta.url), "utf8");

  // 1. Read-only schedule visibility vs signed-in visibility
  const sMine = L.fromModule({ id: 0, claimable: "100", claimed: "0", total: "1000", cancelled: false, mine: { beneficiary: true } });
  const sOther = L.fromModule({ id: "addr1", claimable: "200", claimed: "0", total: "1000", cancelled: false, mine: { beneficiary: false } });
  const sUnvested = L.fromModule({ id: "addr2", claimable: "0", claimed: "0", total: "1000", cancelled: false, mine: { beneficiary: false } });
  check("0.11.0: visibleSchedules shows all chain schedules in read-only mode and only mine with a signer", [
    L.visibleSchedules([sMine, sOther, sUnvested], "claimable", true).length,
    L.visibleSchedules([sMine, sOther, sUnvested], "claimable", false).length,
    L.visibleSchedules([sMine, sOther, sUnvested], "unvested", false).length,
    L.visibleMenuItems([sMine, sOther, sUnvested], true)[0].count,
    L.visibleMenuItems([sMine, sOther, sUnvested], false)[0].count,
    L.visibleMenuItems([sMine, sOther, sUnvested], false)[1].count,
  ], [1, 2, 1, 1, -1, -1]);

  // 2. Signer banner states (no wallet, locked wallet folder, other zone, signed in)
  check("0.11.0: signerBanner covers read-only, locked folder, other zone, and hides when signed in", [
    L.signerBanner({ hasSigner: true, namesState: "connected" }),
    L.signerBanner({ hasSigner: false, namesState: "choose" }),
    L.signerBanner({ hasSigner: false, namesState: "missing" }).mode,
    L.signerBanner({ hasSigner: false, walletFolderLocked: true, walletDir: "~/.lee/wallet", namesState: "missing" }).mode,
    L.signerBanner({ hasSigner: false, walletFolderLocked: true, walletDir: "~/.lee/wallet", namesState: "missing" }).body.includes(L.WALLET_LOCKED_TEXT),
    L.signerBanner({ hasSigner: false, namesState: "otherZone", networkName: "lez-testnet" }).mode,
  ], [null, null, "readonly", "locked", true, "otherZone"]);

  // 3. Plain one-sentence wallet-folder errors
  check("0.11.0: walletFolderError maps missing folder, locked, wrong password, and wrong network to plain sentences", [
    L.walletFolderError("no wallet at /tmp/nope"),
    L.walletFolderError("the wallet is encrypted: give its password"),
    L.walletFolderError("AEAD decrypt failed"),
    L.walletFolderError("https://rpc serves zone aa, not bb"),
    L.walletFolderError(""),
  ], [
    "No LEZ wallet folder found at that path.",
    "This wallet folder is locked. Enter its password to open it.",
    "Wrong password for this wallet folder.",
    "This network does not match the expected chain or zone. Check Network settings.",
    "Couldn't open the wallet folder.",
  ]);

  // 4. Read-only action notices
  check("0.11.0: needsSignerLine explains each action and names both signers", [
    L.needsSignerLine("claim"),
    L.needsSignerLine("create"),
    L.needsSignerLine("transfer"),
    L.needsSignerLine("manage"),
  ].every(t => t.includes("Names Wallet") && t.includes("LEZ wallet folder")), true);

  // 5. Wallet-folder public claim fee summary
  check("0.11.0: walletPublicFee formats simulated fee, covered, short, and reverts", [
    L.walletPublicFee({ claimable: "100", estimated_fee: "466192", estimated_fee_display: "466,192 LEZ", fee_simulated: true, fee_covered: true, fee_available_display: "10,000,000 LEZ" }, 0).ok,
    L.walletPublicFee({ claimable: "100", estimated_fee: "466192", estimated_fee_display: "466,192 LEZ", fee_simulated: true, fee_covered: false, short_by: "200000", short_by_display: "200,000 LEZ" }, 0).ok,
    L.walletPublicFee({ claimable: "100", estimated_fee: "466192", estimated_fee_display: "466,192 LEZ", fee_simulated: true, fee_covered: false, short_by: "200000", short_by_display: "200,000 LEZ" }, 0).status.includes("200,000 LEZ"),
    L.walletPublicFee({ claimable: "100", estimated_fee: "0", fee_simulated: true, revert_reason: "no token holding" }, 0).ok,
    L.walletPublicFee({ claimable: "0", estimated_fee: "0", fee_simulated: false }, 0).ok,
  ], [true, false, true, false, false]);

  // 6. Wallet-folder private claim check (covered + short of gas + full disclosure)
  const privDisc = "Privacy disclosure — claim to a private account\nNot traceable: Private/Dest";
  const privCov = L.walletPrivateCheck({
    claimable: "31333", estimated_fee: "5559408", estimated_fee_display: "5,559,408 LEZ",
    fee_reserve: "5657976", fee_reserve_display: "5,657,976 LEZ",
    fee_needed: "5657976", fee_needed_display: "5,657,976 LEZ",
    fee_available: "28431410", fee_available_display: "28,431,410 LEZ",
    short_by: "0", short_by_display: "0 LEZ",
    fee_simulated: true, fee_covered: true, beneficiary: "11".repeat(32),
    beneficiary_base58: L.base58Of("11".repeat(32)), disclosure: privDisc,
  }, 0, { ["11".repeat(32)]: "alice" });
  const privShort = L.walletPrivateCheck({
    claimable: "31333", estimated_fee: "5559408", estimated_fee_display: "5,559,408 LEZ",
    fee_reserve: "5657976", fee_reserve_display: "5,657,976 LEZ",
    fee_needed: "5657976", fee_needed_display: "5,657,976 LEZ",
    fee_available: "2000000", fee_available_display: "2,000,000 LEZ",
    short_by: "3657976", short_by_display: "3,657,976 LEZ",
    fee_simulated: true, fee_covered: false, beneficiary: "11".repeat(32),
    beneficiary_base58: L.base58Of("11".repeat(32)), disclosure: privDisc,
  }, 0, { ["11".repeat(32)]: "alice" });
  check("0.11.0: walletPrivateCheck passes when covered, blocks with exact shortfall when short, and preserves disclosure", [
    privCov.parsed.ok,
    privCov.disclosure,
    privShort.parsed.ok,
    privShort.parsed.status.includes("3,657,976 LEZ"),
    privShort.parsed.status.includes("2,000,000 LEZ"),
    privShort.parsed.status.includes("5,657,976 LEZ"),
  ], [true, privDisc, false, true, true, true]);

  // 7. Proving progress wording + elapsed time
  check("0.11.0: walletProvingLine shows required proving notice and elapsed time", [
    L.walletProvingLine(1000, 1000),
    L.walletProvingLine(1000, 43000),
    L.walletProvingLine(1000, 136000),
  ], [
    "Proving on this computer; this takes 5–10 minutes. Keep Vest open. Elapsed: 0 s.",
    "Proving on this computer; this takes 5–10 minutes. Keep Vest open. Elapsed: 42 s.",
    "Proving on this computer; this takes 5–10 minutes. Keep Vest open. Elapsed: 2 min 15 s.",
  ]);

  // 8. Confirmation sheets for wallet-folder direct writes
  const sampleSched = L.fromModule({ id: 2, beneficiary: "22".repeat(32), creator: "11".repeat(32), cancel_authority: "11".repeat(32), milestone_authority: "11".repeat(32), total: "1000", total_display: "1,000 LEZ", claimed: "0", claimed_display: "0 LEZ", locked: "1000", locked_display: "1,000 LEZ" });
  const nameMap = { ["11".repeat(32)]: "alice", ["22".repeat(32)]: "bob" };
  check("0.11.0: walletActionSheet states what will be sent and from which account for all 5 write kinds", [
    L.walletActionSheet("create", { kind: "linear", amountDisplay: "1,000 LEZ", toLabel: "bob", creator: "11".repeat(32) }, nameMap).from.includes("alice"),
    L.walletActionSheet("cancel", { schedule: sampleSched }, nameMap).from.includes("alice"),
    L.walletActionSheet("irrevocable", { schedule: sampleSched }, nameMap).from.includes("alice"),
    L.walletActionSheet("signal", { schedule: sampleSched, index: 0, amountDisplay: "400 LEZ" }, nameMap).what.includes("Milestone 1 (400 LEZ)"),
    L.walletActionSheet("transfer", { schedule: sampleSched, targetLabel: "carol" }, nameMap).from.includes("bob"),
  ], [true, true, true, true, true]);

  // 9. QML & module wiring invariants (no startup wallet reset, no blocking card, masked password, exported module methods, wording rules, render scenarios, module Cargo versions)
  check("0.11.0: Main.qml removes startup wallet reset and blocking card, masks password, wires sheets and proving poller", [
    !qml.includes('Heading { text: "Vest needs Names Wallet" }'),
    !qml.includes('if (r.signer === "wallet") {\n                call("configure", [JSON.stringify({ signer: "names" })]'),
    qml.includes('objectName: "vest.signerBanner"'),
    qml.includes('objectName: "vest.walletCreateSheet"'),
    qml.includes('objectName: "vest.walletTransferSheet"'),
    qml.includes('objectName: "vest.walletProvingLine"'),
    qml.includes("Timer { id: walletPrivatePollTimer"),
    fieldQml.includes("echoMode: field.secret ? TextInput.Password : TextInput.Normal"),
    !/only you can see it/i.test(qml) && !/only you can see it/i.test(logicSrc),
  ], [true, true, true, true, true, true, true, true, true]);

  check("0.11.0: Rust module exports close_wallet, claim_private_start, claim_private_status with string params and 0.10.0 Cargo versions", [
    rustLib.includes("fn close_wallet(&mut self) -> String;"),
    rustLib.includes("fn claim_private_start(&mut self, id: String, target: String) -> String;"),
    rustLib.includes("fn claim_private_status(&mut self, job_id: String) -> String;"),
    coreCargo.includes('version = "0.10.2"'),
    rustCargo.includes('version = "0.10.2"'),
  ], [true, true, true, true, true]);

  check("0.11.0: render.py includes all 7 new scenarios", [
    '"readonly-no-wallet"',
    '"wallet-folder-setup"',
    '"wallet-folder-locked"',
    '"wallet-folder-public-claim"',
    '"wallet-folder-private-claim-covered"',
    '"wallet-folder-private-claim-short"',
    '"wallet-folder-proving"',
  ].every(s => renderPy.includes(s)), true);

  // ── 0.11.0 review fixes ────────────────────────────────────────────────────────
  const idleLock = L.walletProvingLock(null);
  const activeLock = L.walletProvingLock({ job: "pc-1", scheduleId: "0", startedAt: 1000 });
  check("0.11.0 fix 1: walletProvingLock gates signer, folder open/close, and network save while proving", [
    idleLock.proving,
    idleLock.canChangeSigner,
    idleLock.canCloseFolder,
    idleLock.canOpenFolder,
    idleLock.canSaveNetwork,
    idleLock.reason,
    activeLock.proving,
    activeLock.canChangeSigner,
    activeLock.canCloseFolder,
    activeLock.canOpenFolder,
    activeLock.canSaveNetwork,
    activeLock.reason.includes("proving"),
  ], [false, true, true, true, true, "", true, false, false, false, false, true]);

  check("0.11.0 fix 3: walletFolderError leaves macbook.local and missing network-file errors alone", [
    L.walletFolderError("could not reach http://macbook.local:8080: connection refused"),
    L.walletFolderError("/tmp/missing-net.json: No such file or directory"),
  ], [
    "could not reach http://macbook.local:8080: connection refused",
    "/tmp/missing-net.json: No such file or directory",
  ]);

  const badPwReply = {
    ok: false,
    error: "Wrong password for this wallet folder.",
    connected: true,
    signer: "wallet",
    wallet_open: false,
    wallet_locked: true,
    settings: { wallet_dir: "~/.lee/wallet" },
  };
  const badPwOutcome = L.walletOpenOutcome(badPwReply);
  const badPwBanner = L.signerBanner({
    hasSigner: false,
    walletFolderLocked: badPwOutcome.locked,
    walletDir: badPwReply.settings.wallet_dir,
    namesState: "missing",
    chainOpen: badPwOutcome.keepReadOnly,
  });
  check("0.11.0 fix 4: failed wallet open keeps read-only view, locked banner password field, and plain error", [
    badPwOutcome.ok,
    badPwOutcome.keepReadOnly,
    badPwOutcome.locked,
    badPwOutcome.error,
    badPwBanner && badPwBanner.mode,
    L.walletOpenOutcome({ ok: false, proving: true, error: "A private claim is still proving." }).proving,
  ], [false, true, true, "Wrong password for this wallet folder.", "locked", true]);

  const timeoutReply = L.reply("");
  check("0.11.0 fix 5: walletClaimPollAction retries on timeout/transient errors and ends only on done/failed/unknown", [
    L.walletClaimPollAction({ ok: true, status: "running" }).action,
    L.walletClaimPollAction(timeoutReply).action,
    L.walletClaimPollAction(timeoutReply).note,
    L.walletClaimPollAction({ ok: false, error: "temporary hiccup" }).action,
    L.walletClaimPollAction({ ok: false, unknown: true, error: "Unknown private claim job." }).action,
    L.walletClaimPollAction({ ok: true, status: "done" }).action,
    L.walletClaimPollAction({ ok: true, status: "failed", error: "reverted" }).action,
    L.walletProvingLine(1000, 43000, L.WALLET_POLL_RETRY_LINE),
  ], [
    "running",
    "retry",
    "Still proving; checking again…",
    "retry",
    "unknown",
    "done",
    "failed",
    "Proving on this computer; this takes 5–10 minutes. Keep Vest open. Elapsed: 42 s. Still proving; checking again…",
  ]);

  check("0.11.0 fix 5: walletWriteUnclear detects timed-out or unclear replies vs explicit errors", [
    L.walletWriteUnclear(timeoutReply),
    L.walletWriteUnclear({ ok: false, error: "Request timed out" }),
    L.walletWriteUnclear({ ok: false, error: "" }),
    L.walletWriteUnclear({ ok: false, error: "Not enough balance." }),
    L.walletWriteUnclear({ ok: true }),
  ], [true, true, true, false, false]);

  check("0.11.0 fixes 1/4/5/7: QML proving locks, resume card, unclear write guard, and render.py lez() fixtures", [
    qml.includes('objectName: "vest.settingsProvingLockLine"'),
    qml.includes('objectName: "vest.networkProvingLockLine"'),
    qml.includes('objectName: "vest.walletProvingCard"'),
    qml.includes("maybeResumeWalletPrivateClaim()"),
    qml.includes("Logic.walletOpenOutcome(r)"),
    qml.includes("Logic.walletClaimPollAction(r,"),
    qml.includes("Logic.WALLET_WRITE_UNCLEAR_LINE"),
    !renderPy.includes('"31,333 LEZ"') && renderPy.includes('lez("31333")'),
  ], [true, true, true, true, true, true, true, true]);

  // ── 0.11.0 background wallet-folder sends + busy payee check ───────────────────
  check("0.11.0 send: walletSendingLine formats elapsed time and optional poll retry note", [
    L.walletSendingLine(1000, 1000),
    L.walletSendingLine(1000, 81000),
    L.walletSendingLine(1000, 81000, L.WALLET_SEND_POLL_RETRY_LINE),
  ], [
    "Preparing and signing… (about 30 s). Elapsed: 0 s.",
    "Preparing and signing… (about 30 s). Elapsed: 1 min 20 s.",
    "Preparing and signing… (about 30 s). Elapsed: 1 min 20 s. Still sending; checking again…",
  ]);

  const sendDone = { ok: true, state: "done", elapsed_ms: 82000, result: { ok: true, id: 4, tx: { hash: "ab".repeat(32) } } };
  const sendFailed = { ok: true, state: "failed", elapsed_ms: 12000, result: { ok: false, error: "Not enough balance.", code: 1002 } };
  const sendTimeout = { ok: false, error: "Basecamp refused the call (wallet_send_status): timeout." };
  check("0.11.0 send: walletSendPollAction classifies running, done, failed, unknown, and poll failures", [
    L.walletSendPollAction({ ok: true, state: "running", elapsed_ms: 5000 }).action,
    L.walletSendPollAction(sendDone).action,
    L.walletSendPollAction(sendDone).result.id,
    L.walletSendPollAction(sendFailed).action,
    L.walletSendPollAction(sendFailed).result.error,
    L.walletSendPollAction({ ok: false, unknown: true, error: "Unknown send job." }).action,
    L.walletSendPollAction({ ok: false, unknown: true, error: "Unknown send job." }).error,
    L.walletSendPollAction(sendTimeout).action,
    L.walletSendPollAction(sendTimeout).note,
    L.walletSendPollAction(timeoutReply).action,
    L.walletSendPollAction(timeoutReply).note,
  ], [
    "running",
    "done",
    4,
    "failed",
    "Not enough balance.",
    "unknown",
    "No answer yet. Check the list before sending again.",
    "retry",
    "Still sending; checking again…",
    "retry",
    "Still sending; checking again…",
  ]);

  const sendLock = L.walletProvingLock(null, { job: "ws-1", kind: "create", startedAt: 1000 });
  check("0.11.0 send: walletProvingLock and walletOpenOutcome lock signer/folder/network while sending", [
    sendLock.proving,
    sendLock.sending,
    sendLock.canChangeSigner,
    sendLock.canCloseFolder,
    sendLock.canOpenFolder,
    sendLock.canSaveNetwork,
    sendLock.reason.includes("still being sent"),
    L.walletOpenOutcome({ ok: false, sending: true, error: "A transaction is still being sent." }).sending,
  ], [true, true, false, false, false, false, true, true]);

  const addr = "2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD";
  const hexAddr = "11".repeat(32);
  const addrTimeout = L.payeeLine(addr, { ok: false, error: "Basecamp refused the call (resolve_name): timeout." }, "wallet");
  const hexNoAnswer = L.payeeLine(hexAddr, timeoutReply, "wallet");
  const nameTimeout = L.payeeLine("alice", { ok: false, error: "Basecamp refused the call (resolve_name): timeout." }, "wallet");
  const nameNoAnswer = L.payeeLine("alice.lez", timeoutReply, "wallet");
  check("0.11.0 send: wallet-mode payeeLine and payeeBlocksCreate handle module timeout/no-answer for addresses vs LNS names", [
    addrTimeout.ok,
    addrTimeout.proceed,
    addrTimeout.text,
    L.payeeBlocksCreate(addrTimeout, "wallet"),
    hexNoAnswer.proceed,
    hexNoAnswer.text,
    L.payeeBlocksCreate(hexNoAnswer, "wallet"),
    nameTimeout.ok,
    nameTimeout.proceed,
    nameTimeout.text,
    L.payeeBlocksCreate(nameTimeout, "wallet"),
    nameNoAnswer.proceed,
    nameNoAnswer.text,
    L.payeeBlocksCreate(nameNoAnswer, "wallet"),
  ], [
    false,
    true,
    "Couldn't check this just now. Vest will check again when you create.",
    false,
    true,
    "Couldn't check this just now. Vest will check again when you create.",
    false,
    false,
    false,
    "Couldn't look up this name just now. Try again in a moment.",
    true,
    false,
    "Couldn't look up this name just now. Try again in a moment.",
    true,
  ]);

  // Item 5: Names Wallet mode keeps commit 9488047 payee/transfer words & blocking; wallet-mode transfer says "when you transfer".
  const namesAddrTimeout = L.payeeLine(addr, { ok: false, error: "Basecamp refused the call (resolve_name): timeout." }, "names");
  const namesAddrTimedOut = L.payeeLine(addr, { ok: false, error: "request timed out" }, "names");
  const defaultAddrTimeout = L.payeeLine(addr, { ok: false, error: "Basecamp refused the call (resolve_name): timeout." });
  const walletTransferAddr = L.transferToLine(addr, timeoutReply, "wallet");
  const walletTransferName = L.transferToLine("alice", timeoutReply, "wallet");
  const namesTransferAddr = L.transferToLine(addr, { ok: false, error: "Basecamp refused the call (resolve_name): timeout." }, "names");
  check("0.11.0 send fix 5: Names mode matches 9488047 and wallet-mode transfer says 'when you transfer'", [
    namesAddrTimeout.proceed,
    namesAddrTimeout.text,
    L.payeeBlocksCreate(namesAddrTimeout, "names"),
    L.payeeBlocksCreate(addrTimeout, "names"),
    namesAddrTimedOut.retry,
    namesAddrTimedOut.text,
    defaultAddrTimeout.text,
    walletTransferAddr.proceed,
    walletTransferAddr.text,
    walletTransferName.proceed,
    walletTransferName.text,
    namesTransferAddr.proceed,
    namesTransferAddr.text,
  ], [
    undefined,
    "That isn't an address or an LNS name Vest can find: Basecamp refused the call (resolve_name): timeout.",
    true,
    true,
    true,
    "Couldn't check " + addr + " just now: request timed out",
    "That isn't an address or an LNS name Vest can find: Basecamp refused the call (resolve_name): timeout.",
    true,
    "Couldn't check this just now. Vest will check again when you transfer.",
    false,
    "Couldn't look up this name just now. Try again in a moment.",
    undefined,
    "That isn't an address or an LNS name Vest can find: Basecamp refused the call (resolve_name): timeout.",
  ]);

  // Item 4: walletWriteUnclear covers real error strings from sdk/src/lez.rs and lib.rs.
  check("0.11.0 send fix 4: walletWriteUnclear matches real lez.rs and lib.rs unclear failures vs explicit errors", [
    L.walletWriteUnclear({ ok: false, error: "backend I/O error: deadbeef not included: timed out" }),
    L.walletWriteUnclear({ ok: false, error: "0123456789abcdef not included: sequencer busy" }),
    L.walletWriteUnclear({ ok: false, error: "The transaction returned an unreadable reply." }),
    L.walletWriteUnclear({ ok: false, error: "Sending the transaction stopped unexpectedly." }),
    L.walletWriteUnclear({ ok: false, error: "The private claim returned an unreadable reply." }),
    L.walletWriteUnclear({ ok: false, error: "Private claim proving stopped unexpectedly." }),
    L.walletWriteUnclear({ ok: false, error: "RPC call failed: operation timed out" }),
    L.walletWriteUnclear({ ok: false, error: "Not enough balance." }),
    L.walletWriteUnclear({ ok: false, error: "schedule is not transferable" }),
    L.walletWriteUnclear({ ok: false, error: "transaction reverted" }),
  ], [true, true, true, true, true, true, true, false, false, false]);

  // Item 2: walletSendStartPollAction recovers timed-out starts without dropping running jobs.
  const t0 = 1_000_000;
  const idleEarly = L.walletSendStartPollAction({ ok: true, state: "idle" }, { startSentAt: t0, idleHits: 1, failures: 0 }, t0 + 59_000);
  const idleFirst = L.walletSendStartPollAction({ ok: true, state: "idle" }, { startSentAt: t0, idleHits: 0, failures: 3 }, t0 + 60_000);
  const idleSecond = L.walletSendStartPollAction({ ok: true, state: "idle" }, { startSentAt: t0, idleHits: idleFirst.idleHits, failures: 0 }, t0 + 65_000);
  const idleBrokenByFail = L.walletSendStartPollAction(sendTimeout, { startSentAt: t0, idleHits: 1, failures: 0 }, t0 + 65_000);
  const recoveredRun = L.walletSendStartPollAction({ ok: true, state: "running", job: "ws-7", kind: "create", elapsed_ms: 12000 }, { startSentAt: t0, idleHits: 1, failures: 4 }, t0 + 70_000);
  const recoveredDone = L.walletSendStartPollAction(sendDone, { startSentAt: t0, idleHits: 0, failures: 2 }, t0 + 75_000);
  const recoveredFail = L.walletSendStartPollAction(sendFailed, { startSentAt: t0, idleHits: 0, failures: 2 }, t0 + 75_000);
  const startMissing = L.walletSendStartPollAction({ ok: false, missing: true, error: "missing" }, { startSentAt: t0, idleHits: 0, failures: 0 }, t0 + 5_000);
  const pendingLock = L.walletProvingLock(null, { job: "", pendingStart: true, kind: "create", startedAt: t0 });
  check("0.11.0 send fix 2: walletSendStartPollAction recovers job/result or waits for 2 clean idles after 60 s", [
    idleEarly.action,
    idleEarly.idleHits,
    idleFirst.action,
    idleFirst.idleHits,
    idleFirst.failures,
    idleSecond.action,
    idleSecond.error,
    idleBrokenByFail.action,
    idleBrokenByFail.idleHits,
    idleBrokenByFail.failures,
    recoveredRun.action,
    recoveredRun.job,
    recoveredDone.action,
    recoveredDone.result.id,
    recoveredFail.action,
    recoveredFail.result.error,
    startMissing.action,
    pendingLock.sending,
    pendingLock.canChangeSigner,
  ], [
    "retry", 0,
    "retry", 1, 0,
    "giveup", L.WALLET_WRITE_UNCLEAR_LINE,
    "retry", 0, 1,
    "running", "ws-7",
    "done", 4,
    "failed", "Not enough balance.",
    "giveup",
    true, false,
  ]);

  // Item 7: pollers cap at 60 consecutive failures and stop immediately on missing: true.
  const missingReply = { ok: false, missing: true, error: "The Vesting module isn't installed." };
  check("0.11.0 send fix 7: walletSendPollAction and walletClaimPollAction stop on missing:true or 60 failed polls", [
    L.walletSendPollAction(missingReply, 0).action,
    L.walletSendPollAction(missingReply, 0).error,
    L.walletSendPollAction(sendTimeout, 58).action,
    L.walletSendPollAction(sendTimeout, 59).action,
    L.walletSendPollAction(sendTimeout, 59).error,
    L.walletClaimPollAction(missingReply, 0).action,
    L.walletClaimPollAction(missingReply, 0).error,
    L.walletClaimPollAction(timeoutReply, 58).action,
    L.walletClaimPollAction(timeoutReply, 59).action,
    L.walletClaimPollAction(timeoutReply, 59).error,
  ], [
    "giveup", L.WALLET_WRITE_UNCLEAR_LINE,
    "retry",
    "giveup", L.WALLET_WRITE_UNCLEAR_LINE,
    "giveup", L.WALLET_WRITE_UNCLEAR_LINE,
    "retry",
    "giveup", L.WALLET_WRITE_UNCLEAR_LINE,
  ]);

  // Item 6: sameTranches compares sent milestone fields before clearing.
  check("0.11.0 send fix 6: sameTranches matches identical tranche lists only", [
    L.sameTranches(["400", "600"], ["400", "600"]),
    L.sameTranches(["400", "600"], ["400", "700"]),
    L.sameTranches(["400"], ["400", "600"]),
    L.sameTranches(null, ["400"]),
  ], [true, false, false, false]);

  check("0.11.0 send: QML uses wallet_send_start/status (5 s poll), exports in rust-lib, and render scenes", [
    qml.includes('call("wallet_send_start"'),
    qml.includes('call("wallet_send_status"'),
    qml.includes("Timer { id: walletSendPollTimer; interval: 3000") && qml.includes("Logic.walletSendPollInterval("),
    qml.includes("Timer { id: walletSendResumeTimer; interval: 5000"),
    qml.includes("Timer { id: walletProvingResumeTimer; interval: 5000"),
    qml.includes("maybeResumeWalletSend()"),
    qml.includes("refreshAfterWalletWrite()"),
    qml.includes("Logic.payeeBlocksCreate(root.payee, root.activeSigner)"),
    qml.includes("Logic.walletSendPollAction(r,"),
    qml.includes("Logic.walletSendStartPollAction(r,"),
    qml.includes("}, 120000)"),
    qml.includes("Logic.sameTranches(cTranches, sv.tranches)"),
    qml.includes("(root.isWalletSigner() && root.payee.proceed)"),
    qml.includes("(root.isWalletSigner() && root.transferTo.proceed)"),
    !qml.includes('call("claim_public"'),
    !qml.includes('call("create",'),
    !qml.includes('call("cancel",'),
    !qml.includes('call("make_irrevocable",'),
    !qml.includes('call("signal_milestone",'),
    !qml.includes('call("transfer_beneficiary",'),
    rustLib.includes("fn wallet_send_start(&mut self, kind: String, args_json: String) -> String;"),
    rustLib.includes("fn wallet_send_status(&mut self, job: String) -> String;"),
    renderPy.includes('"wallet-folder-sending"'),
    renderPy.includes('"wallet-folder-send-poll-failed"'),
  ], [
    true, true, true, true, true, true, true, true,
    true, true, true, true, true, true, true, true,
    true, true, true, true, true, true, true, true,
  ]);
}

// ── U4: Names-mode public claim fee estimate & non-blocking fallback ───────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const renderPy = readFileSync(new URL("./tools/render.py", import.meta.url), "utf8");

  const cov = L.namesPublicFee({
    claimable: "415",
    estimated_fee: "473368",
    estimated_fee_display: "473,368 LEZ",
    fee_reserve: "590344",
    fee_needed: "590344",
    fee_simulated: true,
    fee_covered: true,
    fee_available: "29263768",
    fee_available_display: "29,263,768 LEZ",
  }, "alice", 0);
  check("U4: namesPublicFee shows About fee + Names Wallet sentence + reserve-checked fee note", [
    cov.fee,
    cov.status,
    cov.ok,
    cov.alarm,
  ], [
    "About 473,368 LEZ. Names Wallet shows the exact fee before you approve.",
    "Fee check: ok (holds 29,263,768 LEZ; Names Wallet may hold more than the fee while the call runs)",
    true,
    false,
  ]);

  const short = L.namesPublicFee({
    claimable: "41",
    estimated_fee: "473368",
    estimated_fee_display: "473,368 LEZ",
    fee_simulated: true,
    fee_covered: false,
    fee_available_display: "0 LEZ",
    fee_needed_display: "583,400 LEZ",
    short_by: "583400",
    short_by_display: "583,400 LEZ",
  }, "alice", 0);
  check("U4: namesPublicFee shows exact shortfall in alarm style without blocking Names approval", [
    short.fee.startsWith("About 473,368 LEZ. "),
    short.fee.includes("Names Wallet shows the exact fee before you approve."),
    short.status.includes("583,400 LEZ"),
    short.status.includes("holds 0 LEZ"),
    short.ok,
    short.alarm,
  ], [true, true, true, true, true, true]);

  const failed = L.namesPublicFee(null, "alice", 0);
  const unsim = L.namesPublicFee({ claimable: "415", estimated_fee: "0", fee_simulated: false }, "alice", 0);
  check("U4: namesPublicFee falls back gracefully on failure/timeout and never blocks", [
    failed.fee,
    failed.status,
    failed.ok,
    failed.alarm,
    unsim.fee,
    unsim.ok,
  ], [
    "Couldn't estimate the fee just now. Names Wallet shows it before you approve.",
    "",
    true,
    false,
    "Couldn't estimate the fee just now. Names Wallet shows it before you approve.",
    true,
  ]);

  check("U4: Main.qml quotes public claim fee in Names mode without blocking and render.py covers it", [
    qml.includes('call("pre_claim_summary", [Logic.scheduleArg(s), payerArg]'),
    qml.includes("Logic.namesPublicFee("),
    qml.includes("root.confirm.feeText"),
    qml.includes('objectName: "vest.feeCheckLine"'),
    renderPy.includes('"claim-confirm-fee-estimate"'),
  ], [true, true, true, true, true]);
}

// ── Job D: Add token, one account per token, payout shares token id ────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const rustLib = readFileSync(new URL("./module/rust-lib/src/lib.rs", import.meta.url), "utf8");
  const renderPy = readFileSync(new URL("./tools/render.py", import.meta.url), "utf8");

  const ACCT_LEZ = "11".repeat(32);
  const ACCT_TOK = "22".repeat(32);
  const ACCT_OTHER = "33".repeat(32);
  const TOK_ACME = "64".repeat(32);
  const TOK_GOLD = "65".repeat(32);
  const ACME_B58 = L.base58Of(TOK_ACME);
  const GOLD_B58 = L.base58Of(TOK_GOLD);
  const SCHED_B58 = L.base58Of("44".repeat(32));

  // 1. Payout shares the token id: full "Token: <name> · <id>", share hint, and scheduleShareCode / parseScheduleCode.
  const tokReceipt = L.receiptOf({
    id: 7, amountDisplay: "5,000 base units of ACME", kind: "linear",
    start: NOW, end: NOW + DAY, cancelable: true, transferable: false,
    tokenAddr: ACME_B58, tokenName: "ACME",
    fromAddr: L.base58Of(ACCT_TOK), toAddr: L.base58Of(ACCT_LEZ),
    tx: "aa".repeat(32), code: SCHED_B58,
  });
  const lezReceipt = L.receiptOf({
    id: 8, amountDisplay: "100 LEZ", kind: "linear",
    start: NOW, end: NOW + DAY, cancelable: true, transferable: false,
    fromAddr: L.base58Of(ACCT_LEZ), toAddr: L.base58Of(ACCT_OTHER),
    tx: "bb".repeat(32), code: SCHED_B58,
  });
  check("Job D: token receipt shows full '<name> · <id>', payer share hint, and embeds token id in shareCode", [
    tokReceipt.rows[1],
    tokReceipt.share.includes(L.TOKEN_SHARE_HINT),
    tokReceipt.shareCode,
    lezReceipt.share.includes(L.TOKEN_SHARE_HINT),
    lezReceipt.shareCode,
    L.tokenDetailFullText({ token: TOK_ACME, token_base58: ACME_B58, token_name: "ACME" }),
    L.tokenDetailFullText({ token: TOK_ACME, token_base58: ACME_B58, token_name: "LEZ" }),
  ], [
    { key: "Token", value: "ACME · " + ACME_B58, addr: ACME_B58, fullShown: true },
    true,
    SCHED_B58 + " token:" + ACME_B58,
    false,
    SCHED_B58,
    "ACME · " + ACME_B58,
    ACME_B58,
  ]);

  check("Job D: parseScheduleCode reads both new '<schedule> token:<id>' codes and old bare codes", [
    L.parseScheduleCode(SCHED_B58),
    L.parseScheduleCode(SCHED_B58 + " token:" + ACME_B58),
    L.parseScheduleCode(SCHED_B58 + "\nTOKEN=" + ACME_B58),
    L.parseScheduleCode("alice"),
    L.parseScheduleCode("   ").ok,
  ], [
    { ok: true, account: SCHED_B58, token: "", error: "" },
    { ok: true, account: SCHED_B58, token: ACME_B58, error: "" },
    { ok: true, account: SCHED_B58, token: ACME_B58, error: "" },
    { ok: true, account: "alice", token: "", error: "" },
    false,
  ]);

  // 2. Paying out a token: What to pay lists tokens across all accounts + added tokens; paying account IS that token's account + LEZ create fee check.
  const heldAcme = {
    account: ACCT_TOK, account_base58: L.base58Of(ACCT_TOK),
    definition: ACME_B58, definition_hex: TOK_ACME,
    name: "ACME", symbol: null, decimals: 0, balance: "5000", balance_display: "5,000 base units of ACME",
  };
  const addedGold = {
    definition: GOLD_B58, definition_hex: TOK_GOLD,
    name: "GOLD", symbol: null, decimals: 0, total_supply: "1000000",
    account: "",
  };
  const choices = L.payTokenChoices([heldAcme], [
    { definition: ACME_B58, name: "ACME", total_supply: "50000000" }, // deduped with heldAcme
    addedGold,
  ]);
  const accts = [
    { id: ACCT_LEZ, base58: L.base58Of(ACCT_LEZ), private: false, balance: "10000000" },
    { id: ACCT_TOK, base58: L.base58Of(ACCT_TOK), private: false, balance: "500000" }, // short for create fee!
  ];
  const tokPayer = L.tokenCreateAccount(choices[0], accts);
  const feeShort = L.tokenCreateFeeCheck(tokPayer, "0", 0);
  const feeOk = L.tokenCreateFeeCheck({ id: ACCT_TOK, base58: L.base58Of(ACCT_TOK), balance: "3000000" }, "0", 0);
  const namesMissing = L.tokenPayerStatus(choices[1], "names", "100", [], null, "0", 0);
  const walletMissing = L.tokenPayerStatus(choices[1], "wallet", "100", [], null, "0", 0);
  const walletFeeShort = L.tokenPayerStatus(choices[0], "wallet", "100", [], tokPayer, "0", 0);
  check("Job D: payTokenChoices lists tokens (deduped), resolves token's own account, checks LEZ create fee, and gives fixed-account payer line", [
    choices.length,
    choices[0].hasHolding,
    choices[1].hasHolding,
    tokPayer.id,
    feeShort.ok,
    feeShort.shortBy,
    feeShort.line.includes("Move at least 1,425,000 LEZ to it first."),
    feeOk.ok,
    namesMissing.ok,
    namesMissing.receiveAddressHint,
    namesMissing.line === L.fixedAccountPayerLine("GOLD", "", "names"),
    walletMissing.ok,
    walletMissing.line.includes("ordinary public account"),
    walletFeeShort.ok,
    walletFeeShort.shortFee,
  ], [
    2, true, false, ACCT_TOK,
    false, "1425000", true, true,
    false, true, true,
    false, true,
    false, true,
  ]);

  // 3. Receiver: one fixed account per owner & token (same rule on ALL wallets, no account picker).
  const tokSched = L.fromModule({
    id: 9, kind: { type: "linear", start: NOW - DAY, end: NOW + DAY },
    creator: ACCT_OTHER, beneficiary: ACCT_LEZ, token: TOK_ACME, token_base58: ACME_B58, token_name: "ACME",
    total: "5000", claimed: "0", claimable: "500", locked: "4500",
    mine: { beneficiary: true, creator: false, cancel_authority: false, milestone_authority: false },
  });
  const rxWalletHas = L.receiverTokenStatus(tokSched, [heldAcme], true, [], "wallet", false, {});
  const rxWalletNone = L.receiverTokenStatus(tokSched, [], true, [], "wallet", false, {});
  const rxNamesNone = L.receiverTokenStatus(tokSched, [], true, [], "names", false, {});
  const rxNamesOther = L.receiverTokenStatus(tokSched, [{ account: ACCT_LEZ, account_base58: L.base58Of(ACCT_LEZ), definition: GOLD_B58, definition_hex: TOK_GOLD, name: "GOLD", balance: "1" }], true, [], "names", false, {});
  check("Job D: receiverTokenStatus resolves existing token account or offers fixed-account set-up on both wallets without any account picker", [
    rxWalletHas.ready, rxWalletHas.destAccount, rxWalletHas.needsSetup,
    rxWalletNone.ready, rxWalletNone.needsSetup, rxWalletNone.buttonLabel,
    rxNamesNone.ready, rxNamesNone.needsSetup, rxNamesNone.buttonLabel,
    rxNamesOther.ready, rxNamesOther.blockedByOther, rxNamesOther.needsSetup,
  ], [
    true, L.base58Of(ACCT_TOK), false,
    true, true, "Set up your account for ACME",
    true, true, "Set up your account for ACME",
    true, false, true,
  ]);

  // 4. Add token plan sheet view (single-step fixed ATA creation on both wallets) & background progress line.
  const planOneStep = L.addTokenPlanView({
    signer: "wallet", definition: ACME_B58, name: "ACME", total_supply_display: "50,000,000 base units of ACME",
    ready: false, is_ata: true, account: L.base58Of(ACCT_TOK),
    fee_payer: L.base58Of(ACCT_LEZ), fee_payer_balance_display: "5,000,000 LEZ",
    setup_fee_display: "497,440 LEZ", setup_reserve_display: "620,440 LEZ",
    covered: true, short_by_display: "0 LEZ",
  }, 0);
  const planReady = L.addTokenPlanView({
    signer: "wallet", definition: ACME_B58, name: "ACME",
    ready: true, account: L.base58Of(ACCT_TOK), already_added: false,
  }, 0);
  const planNames = L.addTokenPlanView({
    signer: "names", definition: ACME_B58, name: "ACME", already_added: false,
    ready: false, is_ata: true, account: L.base58Of(ACCT_TOK),
    setup_fee_display: "497,440 LEZ", setup_reserve_display: "620,440 LEZ",
  }, 0);
  check("Job D: addTokenPlanView and walletSendingLine format single-step ATA fees, ready state, Names mode, and progress", [
    planOneStep.title, planOneStep.canProceed, planOneStep.stepsLine.includes("1 transaction"), planOneStep.feeLine.includes("497,440 LEZ"),
    planReady.title, planReady.alreadyReady, planReady.buttonLabel,
    planNames.title, planNames.canProceed, planNames.stepsLine.includes("1 transaction"),
    L.walletSendHeading("add_token"),
    L.walletSendingLine(1000, 16000, "", "Setting up your ACME account…"),
    L.walletSendPollAction({ ok: true, state: "running", step: 1, steps: 1, step_label: "Setting up your ACME account…" }, 0).stepLabel,
  ], [
    "Set up your account for ACME", true, true, true,
    "ACME is ready", true, "Remember ACME",
    "Set up your account for ACME", true, true,
    "Adding token",
    "Setting up your ACME account… Elapsed: 15 s.",
    "Setting up your ACME account…",
  ]);

  // 5. QML wiring, Rust exports, read-only Paid from for tokens (no account picker), and render.py scenarios.
  check("Job D: Main.qml, rust-lib, and render.py wire Add token, token id sharing, and all 4 new scenes", [
    qml.includes('objectName: "vest.settingsTokensCard"'),
    qml.includes('objectName: "vest.settingsAddTokenButton"'),
    qml.includes('objectName: "vest.payAddTokenButton"'),
    qml.includes('objectName: "vest.receiverAddTokenButton"'),
    qml.includes('objectName: "vest.detailCopyTokenLink"'),
    qml.includes('objectName: "vest.managedTokenShareHint-"'),
    qml.includes('objectName: "vest.payTokenStatusLine"'),
    qml.includes('objectName: "vest.walletCreateFeeLine"'),
    !qml.includes("Choose the same paying account there"),
    qml.includes('objectName: "vest.payFromTokenLine"'),
    rustLib.includes("fn add_token(&mut self, definition: String) -> String;"),
    rustLib.includes("fn remove_token(&mut self, definition: String) -> String;"),
    rustLib.includes("fn token_setup_plan(&mut self, definition: String) -> String;"),
    rustLib.includes("fn claim_public_to(&mut self, id: String, to: String) -> String;"),
    renderPy.includes('"add-token-sheet"'),
    renderPy.includes('"token-created-receipt"'),
    renderPy.includes('"receiver-needs-holding"'),
    renderPy.includes('"payer-token-receive-address"'),
  ], [true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true]);
}

// ── Job F fix verification tests (+ Job G ATA updates for Findings 4, 6, 9, 11) ─────────
{
  const ACCT_EMPTY = "11".repeat(32);
  const ACCT_FUNDED = "22".repeat(32);
  const TOK_DEF = "64".repeat(32);
  const DEF_B58 = L.base58Of(TOK_DEF);
  const OTHER_DEF = "65".repeat(32);
  const OTHER_B58 = L.base58Of(OTHER_DEF);
  const TP_ACTIVE = L.base58Of("88".repeat(32));
  const TP_OTHER = L.base58Of("99".repeat(32));

  // Finding 4 + Finding 11.2 (both wallets): payTokenChoices picks the ordinary holding with the
  // largest balance; receiverTokenStatus follows rule (a) beneficiary itself holding the token.
  const twoHoldings = [
    { account: ACCT_EMPTY, account_base58: L.base58Of(ACCT_EMPTY), definition: DEF_B58, definition_hex: TOK_DEF, name: "ACME", balance: "0" },
    { account: ACCT_FUNDED, account_base58: L.base58Of(ACCT_FUNDED), definition: DEF_B58, definition_hex: TOK_DEF, name: "ACME", balance: "1000" },
  ];
  const choicesWallet = L.payTokenChoices(twoHoldings, [], "wallet");
  const choicesNames = L.payTokenChoices(twoHoldings, [], "names");
  const schedTwo = L.fromModule({
    id: 14, kind: { type: "linear", start: NOW - DAY, end: NOW + DAY },
    creator: ACCT_FUNDED, beneficiary: ACCT_EMPTY, token: TOK_DEF, token_base58: DEF_B58, token_name: "ACME",
    total: "100", claimed: "0", claimable: "50", locked: "50",
    mine: { beneficiary: true },
  });
  const rxBeneficiaryHolds = L.receiverTokenStatus(schedTwo, twoHoldings, true, [], "wallet", false, {});
  const schedOtherBen = L.fromModule({
    id: 16, kind: { type: "linear", start: NOW - DAY, end: NOW + DAY },
    creator: ACCT_FUNDED, beneficiary: "33".repeat(32), token: TOK_DEF, token_base58: DEF_B58, token_name: "ACME",
    total: "100", claimed: "0", claimable: "50", locked: "50",
    mine: { beneficiary: true },
  });
  const rxLegacyLarger = L.receiverTokenStatus(schedOtherBen, twoHoldings, true, [], "wallet", false, {});
  check("Job F Finding 4 + Job G Finding 11.2: pay picks largest ordinary balance on both wallets; receive prefers beneficiary (rule a), else largest ordinary", [
    choicesWallet.length,
    choicesWallet[0].holdingAccount,
    choicesWallet[0].balance,
    choicesNames[0].holdingAccount,
    rxBeneficiaryHolds.destHex,
    rxLegacyLarger.destHex,
  ], [1, ACCT_FUNDED, "1000", ACCT_FUNDED, ACCT_EMPTY, ACCT_FUNDED]);

  // Finding 5: sponsor deposit helper uses native decimals, never the 18-decimal token's decimals.
  const tknaChoice = {
    definition: DEF_B58, definition_hex: TOK_DEF, name: "Token A", symbol: "TKNA", decimals: 18,
    balance: "5000000000000000000", hasHolding: true, holdingAccount: ACCT_FUNDED, holdingAccountBase58: L.base58Of(ACCT_FUNDED),
  };
  const payer20M = { id: ACCT_FUNDED, base58: L.base58Of(ACCT_FUNDED), balance: "20000000" };
  const sponsorNative = L.sponsorDepositBase(true, "12000000", 0);
  const sponsorOff = L.sponsorDepositBase(false, "12000000", 0);
  const statusSponsored = L.tokenPayerStatus(tknaChoice, "wallet", "", [], payer20M, sponsorNative, 0);
  check("Job F Finding 5: sponsorDepositBase scales by nativeDecimals, not activeTokenDecimals", [
    sponsorNative,
    sponsorOff,
    statusSponsored.ok,
    statusSponsored.feeCheck.need,
  ], ["12000000", "0", true, "13995000"]);

  // Finding 3 residue: 2026-12-13 constants & unread balance says "checking" in wallet mode (Names mode unchanged).
  const unreadWallet = L.tokenCreateFeeCheck({ id: ACCT_FUNDED, base58: L.base58Of(ACCT_FUNDED), balance: null }, "0", 0, "wallet");
  const unreadNames = L.tokenCreateFeeCheck({ id: ACCT_FUNDED, base58: L.base58Of(ACCT_FUNDED), balance: null }, "0", 0, "names");
  const unreadStatusWallet = L.tokenPayerStatus(tknaChoice, "wallet", "", [], { id: ACCT_FUNDED, base58: L.base58Of(ACCT_FUNDED), balance: null }, "0", 0);
  const borderShort = L.tokenCreateFeeCheck({ id: ACCT_FUNDED, base58: L.base58Of(ACCT_FUNDED), balance: "1700000" }, "0", 0, "wallet");
  check("Job F Finding 3 residue: 2026-12-13 fee constants and unread-balance checking state (wallet only)", [
    L.MEASURED_TOKEN_CREATE_FEE,
    L.MEASURED_TOKEN_CREATE_RESERVE,
    L.MEASURED_TOKEN_CREATE_SPONSOR_RESERVE,
    L.MEASURED_NATIVE_CREATE_FEE,
    L.MEASURED_NATIVE_CREATE_RESERVE,
    borderShort.ok,
    unreadWallet.ok,
    unreadWallet.checking,
    unreadWallet.line.toLowerCase().includes("checking"),
    unreadStatusWallet.ok,
    unreadStatusWallet.checking,
    unreadNames.ok,
    unreadNames.checking,
  ], [
    "1521856", "1925000", "1995000", "734968", "941000",
    false,
    false, true, true,
    false, true,
    true, false,
  ]);

  // Finding 9: addTokenPlanView with null fee_payer shows plain line and disables proceed.
  const nullFunderView = L.addTokenPlanView({
    signer: "wallet",
    definition: DEF_B58,
    name: "ACME",
    ready: false,
    is_ata: true,
    fee_payer: null,
    setup_reserve: "620440",
    setup_reserve_display: "620,440 LEZ",
    covered: false,
  }, 0);
  check("Job F Finding 9: addTokenPlanView handles null fee_payer cleanly", [
    nullFunderView.canProceed,
    nullFunderView.shortfallLine,
    nullFunderView.feeLine,
    nullFunderView.stepsLine.includes("from  for"),
  ], [
    false,
    "No account in this wallet folder has enough LEZ for the set-up fee (620,440 LEZ).",
    "",
    false,
  ]);

  // Finding 10: walletProvingLock locks during start-in-flight.
  const startLock = L.walletProvingLock(null, null, true);
  check("Job F Finding 10: walletProvingLock locks while wallet send start is in flight", [
    startLock.proving,
    startLock.canChangeSigner,
    startLock.canCloseFolder,
    startLock.canSaveNetwork,
  ], [true, false, false, false]);

  // Finding 12: earlier-deployment token schedule with no holding in wallet mode does not offer Add token.
  const earlierTokSched = L.fromModule({
    id: 15, earlier: true, program: L.base58Of("aa".repeat(32)), token_program: TP_OTHER,
    kind: { type: "linear", start: NOW - DAY, end: NOW + DAY },
    creator: ACCT_FUNDED, beneficiary: ACCT_EMPTY, token: TOK_DEF, token_base58: DEF_B58, token_name: "VESTTEST",
    total: "100", claimed: "0", claimable: "50", locked: "50",
    mine: { beneficiary: true },
  });
  const rxEarlier = L.receiverTokenStatus(earlierTokSched, [], true, [], "wallet", false, {});
  check("Job F Finding 12: earlier-deployment token schedule in wallet mode does not offer Add token", [
    rxEarlier.ready,
    rxEarlier.needsAddToken,
    rxEarlier.buttonLabel,
    rxEarlier.line.toLowerCase().includes("privately"),
  ], [false, false, "", true]);

  // Finding 13: self-payment warning checks tokenPayerAccount for token creates, creatorAccount for native creates.
  const acctCreator = { id: ACCT_EMPTY, base58: L.base58Of(ACCT_EMPTY) };
  const acctToken = { id: ACCT_FUNDED, base58: L.base58Of(ACCT_FUNDED) };
  check("Job F Finding 13: isSelfPayment checks tokenPayerAccount for token creates", [
    L.isSelfPayment({ ok: true, base58: L.base58Of(ACCT_EMPTY) }, true, acctCreator, acctToken),
    L.isSelfPayment({ ok: true, base58: L.base58Of(ACCT_FUNDED) }, true, acctCreator, acctToken),
    L.isSelfPayment({ ok: true, base58: L.base58Of(ACCT_EMPTY) }, false, acctCreator, acctToken),
    L.isSelfPayment({ ok: true, base58: L.base58Of(ACCT_FUNDED) }, false, acctCreator, acctToken),
  ], [false, true, true, false]);

  // Finding 15: filterAddedTokens filters by active network's token_program and omits hidden rows.
  const filteredAdded = L.filterAddedTokens([
    { definition: DEF_B58, token_program: TP_ACTIVE },
    { definition: OTHER_B58, token_program: TP_OTHER },
    { definition: DEF_B58, token_program: TP_ACTIVE, hidden: true },
  ], TP_ACTIVE);
  check("Job F Finding 15: filterAddedTokens filters by token_program and hides removed pending entries", [
    filteredAdded.length,
    filteredAdded[0].definition,
  ], [1, DEF_B58]);

  // Finding 1 (QML remove confirmation line): explains pending account holds LEZ and is reused on re-add.
  const rmLine = L.removePendingTokenLine("ACME", L.base58Of(ACCT_EMPTY));
  check("Job F Finding 1: removePendingTokenLine explains LEZ and reuse on re-add", [
    rmLine.includes("LEZ"),
    rmLine.includes("reused"),
    rmLine.includes("ACME"),
  ], [true, true, true]);

  // Review E Finding 6 RESOLVED by Job G: Names Wallet mode uses fixed ATA (never blocks on
  // beneficiary holding another token, and still never offers an account picker).
  const sched = L.fromModule({
    id: 12, kind: { type: "linear", start: NOW - DAY, end: NOW + DAY },
    creator: ACCT_FUNDED, beneficiary: ACCT_EMPTY, token: TOK_DEF, token_base58: DEF_B58, token_name: "ACME",
    total: "100", claimed: "0", claimable: "50", locked: "50",
    mine: { beneficiary: true },
  });
  const holdings = [{ account: ACCT_EMPTY, account_base58: L.base58Of(ACCT_EMPTY), definition: OTHER_B58, definition_hex: OTHER_DEF, name: "OTHER", balance: "5" }];
  const accounts = [
    { id: ACCT_EMPTY, base58: L.base58Of(ACCT_EMPTY), private: false },
    { id: ACCT_FUNDED, base58: L.base58Of(ACCT_FUNDED), private: false },
  ];
  const rx = L.receiverTokenStatus(sched, holdings, true, [], "names", false, {});
  const dests = L.claimDestinations(sched, accounts, holdings, true, false, {});
  check("Job G (resolves Review E Finding 6): Names Wallet mode routes public token claim to fixed ATA instead of blocking, with no account picker", [
    rx.ready,
    rx.blockedByOther,
    rx.needsSetup,
    dests.length,
  ], [true, false, true, 0]);
}

// ── Job G: Fixed token account (ATA) helpers on ALL wallets ─────────────────────────────
{
  const BEN = "11".repeat(32);
  const BEN_B58 = L.base58Of(BEN);
  const ATA = "44".repeat(32);
  const ATA_B58 = L.base58Of(ATA);
  const OTHER = "22".repeat(32);
  const OTHER_B58 = L.base58Of(OTHER);
  const TOK = "66".repeat(32);
  const TOK_B58 = L.base58Of(TOK);

  // 1. ataSetupSheetOffer & namesAtaFallbackLine
  const walletOffer = L.ataSetupSheetOffer({
    tokenName: "ACME",
    tokenBase58: TOK_B58,
    ataAccount: ATA_B58,
    feeDisplay: "497,440 LEZ",
    reserveDisplay: "620,440 LEZ",
    feePayer: BEN_B58,
    covered: true,
  });
  const walletShort = L.ataSetupSheetOffer({
    tokenName: "ACME",
    tokenBase58: TOK_B58,
    ataAccount: ATA_B58,
    feeDisplay: "497,440 LEZ",
    reserveDisplay: "620,440 LEZ",
    feePayer: BEN_B58,
    covered: false,
    shortByDisplay: "500,000 LEZ",
  });
  const namesOffer = L.ataSetupSheetOffer({
    tokenName: "ACME",
    tokenBase58: TOK_B58,
    ataAccount: ATA_B58,
    feeDisplay: "497,440 LEZ",
    reserveDisplay: "620,440 LEZ",
  });
  const namesFallback = L.ataSetupSheetOffer({
    tokenName: "ACME",
    tokenBase58: TOK_B58,
    ataAccount: ATA_B58,
    fallbackReason: "Names Wallet refused the ATA create call.",
  });
  check("Job G: ataSetupSheetOffer formats title, fixed address, fee, shortfall, and exact Names fallback", [
    walletOffer.title,
    walletOffer.tokenId,
    walletOffer.fixedAddress,
    walletOffer.canProceed,
    walletOffer.feeLine.includes("497,440 LEZ") && walletOffer.feeLine.includes(L.short(BEN_B58)),
    walletShort.canProceed,
    walletShort.shortfallLine.includes("500,000 LEZ"),
    namesOffer.canProceed,
    namesOffer.feeLine.includes("497,440 LEZ"),
    namesFallback.canProceed,
    namesFallback.fallbackLine,
    L.namesAtaFallbackLine("ACME", TOK_B58),
  ], [
    "Set up your account for ACME",
    TOK_B58,
    ATA_B58,
    true,
    true,
    false,
    true,
    true,
    true,
    false,
    "Open Names Wallet > Tokens and add ACME once, then claim here",
    "Open Names Wallet > Tokens and add ACME once, then claim here",
  ]);

  // 2. Payer side: ATA-only holding cannot pay Vest Create directly; paidFromTokenLine is read-only.
  const ataOnlyHoldings = [
    { account: ATA, account_base58: ATA_B58, definition: TOK_B58, definition_hex: TOK, name: "ACME", balance: "5000", is_ata: true, owner: BEN, owner_base58: BEN_B58 },
  ];
  const mixedHoldings = [
    ...ataOnlyHoldings,
    { account: OTHER, account_base58: OTHER_B58, definition: TOK_B58, definition_hex: TOK, name: "ACME", balance: "200", is_ata: false },
  ];
  const ataOnlyChoices = L.payTokenChoices(ataOnlyHoldings, [], "wallet");
  const mixedChoices = L.payTokenChoices(mixedHoldings, [], "wallet");
  const statusAtaOnlyWallet = L.tokenPayerStatus(ataOnlyChoices[0], "wallet", "100", [], null, "0", 0, true);
  const statusAtaOnlyNames = L.tokenPayerStatus(ataOnlyChoices[0], "names", "100", [], null, "0", 0, true);
  const statusMixedShort = L.tokenPayerStatus(mixedChoices[0], "wallet", "1000", [], { id: OTHER, base58: OTHER_B58, balance: "5000000" }, "0", 0, true);
  check("Job G: payer side distinguishes ordinary holdings from fixed ATA holdings and tells user to move tokens first", [
    ataOnlyChoices.length,
    ataOnlyChoices[0].hasHolding,
    ataOnlyChoices[0].hasAtaHolding,
    ataOnlyChoices[0].ataAccountBase58,
    ataOnlyChoices[0].ataBalance,
    statusAtaOnlyWallet.ok,
    statusAtaOnlyWallet.line === L.fixedAccountPayerLine("ACME", ATA_B58, "wallet"),
    statusAtaOnlyNames.ok,
    statusAtaOnlyNames.line === L.fixedAccountPayerLine("ACME", ATA_B58, "names"),
    mixedChoices[0].hasHolding,
    mixedChoices[0].holdingAccountBase58,
    statusMixedShort.ok,
    statusMixedShort.line === L.fixedAccountPayerLine("ACME", ATA_B58, "wallet"),
  ], [
    1, false, true, ATA_B58, "5000",
    false, true,
    false, true,
    true, OTHER_B58,
    false, true,
  ]);

  // 3. Findings 11.1 & 11.3 in Names Wallet mode + read-only paidFromTokenLine.
  const namesUnread = L.tokenPayerStatus(ataOnlyChoices[0], "names", "100", [], null, "0", 0, false);
  const namesLowLez = L.tokenCreateFeeCheck({ id: OTHER, base58: OTHER_B58, balance: "100000" }, "0", 0, "names");
  const walletLowLez = L.tokenCreateFeeCheck({ id: OTHER, base58: OTHER_B58, balance: "100000" }, "0", 0, "wallet");
  check("Job G (resolves Review E Finding 11.1 & 11.3): Names Wallet does not block before holdings load or on hardcoded create reserve; Paid from is read-only", [
    namesUnread.ok,
    namesLowLez.ok,
    namesLowLez.line.includes("Names Wallet checks the exact fee"),
    walletLowLez.ok,
    L.paidFromTokenLine({ id: OTHER, base58: OTHER_B58, balance: "5000000" }, mixedChoices[0], "wallet", { [OTHER]: "alice" }, 0, true),
    L.paidFromTokenLine(null, ataOnlyChoices[0], "wallet", {}, 0, true).includes("fixed account"),
    L.paidFromTokenLine(null, null, "names", {}, 0, false).includes("Checked on chain"),
  ], [
    true, true, true, false,
    "alice · " + L.short(OTHER_B58) + " · 5,000,000 LEZ",
    true,
    true,
  ]);

  // 4. Receiver lookup order: (a) beneficiary itself -> (b) fixed ATA -> (c) legacy ordinary holding.
  const schedG = L.fromModule({
    id: 21, kind: { type: "linear", start: NOW - DAY, end: NOW + DAY },
    creator: OTHER, beneficiary: BEN, token: TOK, token_base58: TOK_B58, token_name: "ACME",
    total: "1000", claimed: "0", claimable: "250", locked: "750",
    mine: { beneficiary: true },
  });
  const hBen = { account: BEN, account_base58: BEN_B58, definition: TOK_B58, definition_hex: TOK, name: "ACME", balance: "1", is_ata: false };
  const hAta = { account: ATA, account_base58: ATA_B58, definition: TOK_B58, definition_hex: TOK, name: "ACME", balance: "50", is_ata: true, owner: BEN, owner_base58: BEN_B58 };
  const hOrd = { account: OTHER, account_base58: OTHER_B58, definition: TOK_B58, definition_hex: TOK, name: "ACME", balance: "999", is_ata: false };
  check("Job G: findTokenHoldingForSchedule follows (a) beneficiary -> (b) fixed ATA -> (c) legacy ordinary holding", [
    L.findTokenHoldingForSchedule(schedG, [hOrd, hAta, hBen]).account_base58,
    L.findTokenHoldingForSchedule(schedG, [hOrd, hAta]).account_base58,
    L.findTokenHoldingForSchedule(schedG, [hOrd]).account_base58,
    L.findTokenHoldingForSchedule(schedG, []),
  ], [BEN_B58, ATA_B58, OTHER_B58, null]);
}

// ── Job H: live app test fixes (logic through helpers, no string matching on QML) ────
{
  const DEF = "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk";
  const ORD_ADDR = "DSW6CC11111111111111111111111111111111111111";
  const ATA_ADDR = "A7UuounHuRTcZNxDJcieR1YqRMdFp1Qm3W5U3AX3zzQj";

  // 1. Add token sheet labels ordinary holdings as "Your <token> account" + "Copy address",
  //    and "Fixed address" + "Copy fixed address" only when it is the fixed account.
  const ordView = L.addTokenPlanView({
    signer: "wallet",
    definition: DEF,
    name: "Names",
    symbol: "Names",
    decimals: 0,
    ready: true,
    is_ata: false,
    account: ORD_ADDR,
  }, 0);
  const ataReadyView = L.addTokenPlanView({
    signer: "wallet",
    definition: DEF,
    name: "Names",
    symbol: "Names",
    decimals: 0,
    ready: true,
    is_ata: true,
    account: ATA_ADDR,
  }, 0);
  const ataSetupView = L.addTokenPlanView({
    signer: "wallet",
    definition: DEF,
    name: "Names",
    symbol: "Names",
    decimals: 0,
    ready: false,
    is_ata: true,
    account: ATA_ADDR,
    fee_payer: ORD_ADDR,
    fee_payer_balance_display: "10,000,000 LEZ",
    setup_fee: "470960",
    setup_reserve: "588700",
    covered: true,
  }, 0);
  check("Job H #1: addTokenPlanView uses 'Your <token> account' + 'Copy address' for ordinary holdings and 'Fixed address' only for fixed accounts", [
    ordView.isAta, ordView.addressLabel, ordView.copyAddressLabel, ordView.copiedAddressLabel,
    ataReadyView.isAta, ataReadyView.addressLabel, ataReadyView.copyAddressLabel, ataReadyView.copiedAddressLabel,
    ataSetupView.isAta, ataSetupView.addressLabel, ataSetupView.copyAddressLabel, ataSetupView.copiedAddressLabel,
  ], [
    false, "Your Names account", "Copy address", "Address",
    true, "Fixed address", "Copy fixed address", "Fixed address",
    true, "Fixed address", "Copy fixed address", "Fixed address",
  ]);

  // 4. Claim result stays on the schedule acted on, scrolls into view, and never prints at the bottom of Settings.
  const sClaimedOut = L.fromModule({
    id: 7, kind: { type: "linear", start: 1000, end: 2000 },
    total: "300", claimed: "300", claimable: "0", locked: "0",
    mine: { beneficiary: true },
  });
  const sOtherClaimable = L.fromModule({
    id: 8, kind: { type: "linear", start: 1000, end: 2000 },
    total: "500", claimed: "0", claimable: "500", locked: "0",
    mine: { beneficiary: true },
  });
  check("Job H #4: postClaimTab stays on current page (updated in Job M #6), scrollTargetY brings off-screen result into view, and pageResultActive never prints claim result in Settings", [
    L.postClaimTab([sClaimedOut, sOtherClaimable], "7", "claimable", true),
    L.postClaimTab([sClaimedOut, sOtherClaimable], "8", "claimable", true),
    L.scrollTargetY(900, 960, 0, 600, 1200),
    L.scrollTargetY(100, 160, 0, 600, 1200),
    L.scrollTargetY(50, 110, 200, 600, 1200),
    L.pageResultActive({ tab: "settings", resultAt: "claim", resultFor: "7", receiving: false, selectedId: "" }),
    L.pageResultActive({ tab: "settings", resultAt: "create", resultFor: "", receiving: false, selectedId: "" }),
    L.pageResultActive({ tab: "settings", resultAt: "", resultFor: "", receiving: false, selectedId: "" }),
    L.pageResultActive({ tab: "unvested", resultAt: "claim", resultFor: "7", receiving: true, selectedId: "7" }),
    L.pageResultActive({ tab: "unvested", resultAt: "claim", resultFor: "7", receiving: true, selectedId: "8" }),
  ], [
    "claimable",
    "claimable",
    384,
    null,
    26,
    false,
    false,
    true,
    false,
    true,
  ]);

  // 5. Background list timeout retries quietly; shows small plain "Still loading your schedules…" only if empty/stale; never red error.
  const listTimeout = { ok: false, error: "Basecamp refused the call (list): timeout." };
  const bgFresh = L.listRefreshOutcome(listTimeout, { background: true, scanRunning: true, hasSchedules: true, listStale: false, retries: 0 });
  const bgEmpty = L.listRefreshOutcome(listTimeout, { background: true, scanRunning: true, hasSchedules: false, listStale: false, retries: 0 });
  const bgStale = L.listRefreshOutcome(listTimeout, { background: true, scanRunning: false, hasSchedules: true, listStale: true, retries: 1 });
  const hardErr = L.listRefreshOutcome({ ok: false, error: "The Vesting module isn't installed." }, { background: true, scanRunning: true, hasSchedules: false, listStale: false, retries: 0 });
  check("Job H #5: listRefreshOutcome suppresses red timeout errors during background/scan refreshes and shows quiet loading line only when empty or stale", [
    L.isListTimeoutError(listTimeout),
    bgFresh.showRedError, bgFresh.retry, bgFresh.quietLine,
    bgEmpty.showRedError, bgEmpty.retry, bgEmpty.quietLine,
    bgStale.showRedError, bgStale.retry, bgStale.quietLine,
    hardErr.showRedError, hardErr.retry,
  ], [
    true,
    false, true, "",
    false, true, L.LIST_STILL_LOADING_LINE,
    false, true, L.LIST_STILL_LOADING_LINE,
    true, false,
  ]);

  // 6. Immediate wallet send job shows "Preparing and signing… (about 30 s)" at once.
  const immJob = L.initialWalletSendJob(1, "claim", { workingOn: "claim", resultAt: "claim", resultFor: "7", scheduleId: "7" }, 5000);
  check("Job H #6: initialWalletSendJob starts immediately with pendingStart so walletSendingLine shows right away", [
    immJob.pendingStart,
    immJob.kind,
    immJob.scheduleId,
    L.walletProvingLock(null, immJob, false).sending,
    L.walletSendingLine(immJob.startedAt, 5000, immJob.pollNote).startsWith("Preparing and signing… (about 30 s)"),
  ], [true, "claim", "7", true, true]);

  // 7. "Opening…" until accounts are read; never flashes "Open (0 accounts)".
  check("Job H #7: walletFolderStatusLine shows Opening… until accounts load, then real account count", [
    L.walletFolderStatusLine(false, false, 0),
    L.walletFolderStatusLine(true, false, 0),
    L.walletFolderStatusLine(true, true, 1),
    L.walletFolderStatusLine(true, true, 5),
    L.walletFolderStatusLine(true, true, 0),
  ], [
    "",
    "Opening…",
    "Open (1 account)",
    "Open (5 accounts)",
    "Open (0 accounts)",
  ]);

  // 8. One amount helper: applies known decimals ("300 Names", "15.5 Names", "1.5 TKNA"); keeps "base units" only when decimals are unknown.
  check("Job H #8: formatAmount / tokenAmountOf shows '300 Names' when decimals are known and 'base units' only when unknown", [
    L.formatAmount("300", { name: "Names", decimals: 0 }),
    L.formatAmount("1550", { name: "Names", decimals: 2 }),
    L.formatAmount("1500000000000000000", { symbol: "TKNA", name: "Token A", decimals: 18 }),
    L.formatAmount("300", { name: "Names", decimals: null }),
    L.formatAmount("300", { name: "Names" }),
    L.formatAmount("300", {}),
    L.formatAmount("300", { token: "LEZ" }, 0),
    L.tokenAmountOf("300", { name: "Names", decimals: 0 }),
    L.tokenUnit(L.tokenInfo({ name: "Names", decimals: 0 })),
    L.tokenUnit(L.tokenInfo({ name: "Names", decimals: null })),
  ], [
    "300 Names",
    "15.5 Names",
    "1.5 TKNA",
    "300 base units of Names",
    "300 base units of Names",
    "300 base units",
    "300 LEZ",
    "300 Names",
    "Names",
    "base units of Names",
  ]);

  // 9. Holdings refresh guard drops stale older in-flight responses.
  check("Job H #9: holdingsRefreshCurrent accepts only the latest holdings read for the active signer", [
    L.holdingsRefreshCurrent(3, 3, 2, 2, true),
    L.holdingsRefreshCurrent(2, 3, 2, 2, true),
    L.holdingsRefreshCurrent(3, 3, 1, 2, true),
    L.holdingsRefreshCurrent(3, 3, 2, 2, false),
  ], [true, false, false, false]);

  // 10. Scan yields to user-requested reads and opening a wallet folder does not restart a scan on the same network.
  const netA = { rpc: "https://testnet.lez.logos.co", chain_id: "04", zone_id: "52", program: "Ag79c" };
  const netB = { rpc: "https://other.lez.logos.co", chain_id: "04", zone_id: "52", program: "Ag79c" };
  check("Job H #10: shouldPauseScan yields to user reads/writes, isUserReadMethod flags interactive reads, and shouldResetScanOnOpen keeps an existing scan on the same network", [
    L.shouldPauseScan(false, 0),
    L.shouldPauseScan(false, 1),
    L.shouldPauseScan(true, 0),
    L.isUserReadMethod("pre_claim_summary"),
    L.isUserReadMethod("import_schedule"),
    L.isUserReadMethod("check_token"),
    L.isUserReadMethod("discover"),
    L.shouldResetScanOnOpen(netA, netA, true),
    L.shouldResetScanOnOpen(netA, netA, false),
    L.shouldResetScanOnOpen(netA, netB, true),
  ], [false, true, true, true, true, true, false, false, false, true]);

  // ── Job I: Slow-network send survival, sheet states, and UX helpers ────────────

  // A & B: Submitted send shows short tx id immediately with plain slow-network waiting line,
  // backs off polling to 15 s, and NEVER gives up with "No answer yet" once submitted.
  const subHash = "abcdef0123456789abcdef0123456789abcdef01";
  const sentLine = L.walletSendingLine(1000, 13000, "", "Setting up your Names account…", subHash);
  check("Job I A/B: walletSendingLine shows short tx id and plain slow-network waiting copy once submitted", [
    sentLine.includes("Sent · transaction " + L.short(subHash)),
    sentLine.includes("waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking."),
    sentLine.includes("Elapsed: 12 s."),
  ], [true, true, true]);

  check("Job I B: walletSendPollInterval backs off to 15 s steady state", [
    L.walletSendPollInterval(0),
    L.walletSendPollInterval(25000),
    L.walletSendPollInterval(45000),
    L.walletSendPollInterval(120000),
    L.walletSendPollInterval(200000),
    L.walletSendPollInterval(900000),
  ], [3000, 3000, 5000, 10000, 15000, 15000]);

  const transientErr = { ok: false, error: "timeout" };
  check("Job I B: walletSendPollAction never gives up once submitted; only unsubmitted sends may give up", [
    L.walletSendPollAction(transientErr, L.WALLET_POLL_MAX_FAILURES, true).action,
    L.walletSendPollAction(transientErr, L.WALLET_POLL_MAX_FAILURES + 100, true).action,
    L.walletSendPollAction(transientErr, L.WALLET_POLL_MAX_FAILURES, false).action,
    L.walletSendPollAction(transientErr, L.WALLET_POLL_MAX_FAILURES, false).error,
    L.walletSendPollAction({ ok: true, state: "running", tx_hash: subHash, signer: "4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME", nonce: 0, submitted_at: 5000 }, 0, false).txHash,
    L.walletSendPollAction({ ok: true, state: "running", tx_hash: subHash, signer: "4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME", nonce: 0, submitted_at: 5000 }, 0, false).nonce,
  ], ["retry", "retry", "giveup", L.WALLET_WRITE_UNCLEAR_LINE, subHash, 0]);

  // C: "nonce … already pending" is never shown raw; mapped cleanly in parseAlreadyPendingError and poll action.
  const rawNonceErr = "Backend I/O error: Sequencer client error: Refused by the mempool: Account 4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME nonce 0 is already pending.";
  const parsedPending = L.parseAlreadyPendingError(rawNonceErr);
  const pollPendingFail = L.walletSendPollAction({ ok: true, state: "failed", result: { ok: false, error: rawNonceErr } }, 0, false);
  check("Job I C: raw nonce-already-pending is mapped cleanly and never shown raw", [
    parsedPending !== null,
    parsedPending.account,
    parsedPending.nonce,
    parsedPending.message,
    pollPendingFail.alreadyPending,
    pollPendingFail.error,
    L.parseAlreadyPendingError("insufficient funds"),
  ], [
    true,
    "4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME",
    0,
    "An earlier transaction from 4AfzbX…C6ME is still waiting for the network. Vest will continue when it lands.",
    true,
    "An earlier transaction from 4AfzbX…C6ME is still waiting for the network. Vest will continue when it lands.",
    null,
  ]);

  // B & D: Sheet states — no resend button while pending for same account; Close replaces Don't claim;
  // heading becomes "Your Names account is set up. Claim 250 Names?" once fixed account exists.
  const setupConfirm = {
    id: "3", walletSigner: true, needsHolding: true, needsAtaSetup: true,
    feePayer: "4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME",
    ownerBase58: "4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME",
    offer: { title: "Set up your account for Names" },
    pendingAlreadyLine: "",
  };
  const pendingSetupJob = L.initialWalletSendJob(1, "add_token", {
    signer: "4AfzbXB9MmEJfwY2Zg1Lp4cpR8RfowcaKeJ34n7fC6ME",
    txHash: subHash,
    scheduleId: "3",
  }, 1000);
  const setupIdleActions = L.ataSetupSheetActionState(setupConfirm, null);
  const setupRunningActions = L.ataSetupSheetActionState(setupConfirm, pendingSetupJob);
  const setupAlreadyPendingActions = L.ataSetupSheetActionState(
    Object.assign({}, setupConfirm, { pendingAlreadyLine: parsedPending.message }),
    null,
  );
  const afterSetupConfirm = {
    id: "3", walletSigner: true, isPrivate: false, needsHolding: false,
    amountDisplay: "250 Names",
    tokenName: "Names",
    setupJustDone: { label: "Names", tx: subHash, account: "ATA123" },
  };
  check("Job I B/D: sheet hides send-again button while pending, offers Close instead of Don't claim, and transitions heading after set-up", [
    setupIdleActions.showSetupButton,
    setupIdleActions.showCloseButton,
    setupIdleActions.showDontClaimButton,
    setupRunningActions.showSetupButton,
    setupRunningActions.showCloseButton,
    setupRunningActions.showDontClaimButton,
    setupRunningActions.hasSubmittedTx,
    setupAlreadyPendingActions.showSetupButton,
    setupAlreadyPendingActions.showCloseButton,
    L.claimSheetHeading(setupConfirm),
    L.claimSheetHeading(afterSetupConfirm),
    L.claimSheetHeading({ id: "3", isPrivate: false, needsHolding: false, amountDisplay: "250 Names" }),
  ], [
    true, false, true,
    false, true, false, true,
    false, true,
    "Set up your account for Names",
    "Your Names account is set up. Claim 250 Names?",
    "Claim 250 Names?",
  ]);

  // E: "Nothing was sent." only when nothing was sent; if set-up was sent, names tx id and says claim was not sent.
  check("Job I E: cancelClaimResultLine says Nothing was sent only when set-up was not sent", [
    L.cancelClaimResultLine({ setupSent: false, hadRequest: false }),
    L.cancelClaimResultLine({ setupSent: false, hadRequest: true }),
    L.cancelClaimResultLine({ setupSent: true, tokenLabel: "Names", setupTx: subHash }),
  ], [
    "Nothing was sent.",
    "Nothing was sent. The request in Names Wallet was withdrawn.",
    "Your Names account was set up (transaction " + L.short(subHash) + "). The claim was not sent.",
  ]);

  // F: Check claim elapsed counter line.
  check("Job I F: checkClaimWaitLine shows what Check claim is doing and elapsed time", [
    L.checkClaimWaitLine(1000, 1000, "Checking the fee on the network…"),
    L.checkClaimWaitLine(1000, 79000, "Checking the fee on the network…"),
    L.checkClaimWaitLine(1000, 15000, ""),
  ], [
    "Checking the fee on the network… Elapsed: 0 s.",
    "Checking the fee on the network… Elapsed: 1 min 18 s.",
    "Checking the fee on the network… Elapsed: 14 s.",
  ]);

  // G: Wallet status shows "Opening…" while opening or unlocking an encrypted folder before accounts load.
  check("Job I G: walletFolderStatusFromState stays Opening… until accounts are loaded", [
    L.walletFolderStatusFromState(true, false, false, 0),
    L.walletFolderStatusFromState(false, true, false, 0),
    L.walletFolderStatusFromState(false, true, true, 5),
    L.walletFolderStatusFromState(false, false, false, 0),
  ], [
    "Opening…",
    "Opening…",
    "Open (5 accounts)",
    "",
  ]);

  // H: Immediate schedule update on claim + "New: N schedule" banner cleared once fully claimed.
  const schedBefore = {
    id: 4,
    address: "aa".repeat(32),
    token: "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk",
    token_name: "Names",
    decimals: 0,
    total: "250",
    claimed: "0",
    claimed_display: "0 Names",
    claimable: "250",
    claimable_display: "250 Names",
    status: "active",
    cancelled: false,
    mine: { beneficiary: true },
  };
  const afterClaimSchedules = L.applyClaimResultToSchedules(
    [schedBefore],
    "4",
    { amount: "250", claimed_total: "250", claimed_total_display: "250 Names" },
    0,
  );
  const newBannerBefore = [{ id: 4, address: "aa".repeat(32), creator: "11".repeat(32) }];
  check("Job I H: applyClaimResultToSchedules updates row at once and pruneNewFound clears New banner once fully claimed", [
    afterClaimSchedules[0].claimed,
    afterClaimSchedules[0].claimed_display,
    afterClaimSchedules[0].claimable,
    L.isFullyClaimed(afterClaimSchedules[0]),
    L.postClaimTab(afterClaimSchedules, "4", "claimable", true),
    L.pruneNewFound(newBannerBefore, [schedBefore]).length,
    L.pruneNewFound(newBannerBefore, afterClaimSchedules).length,
    L.newLine(L.pruneNewFound(newBannerBefore, afterClaimSchedules), {}),
  ], [
    "250",
    "250 Names",
    "0",
    true,
    "claimable",
    1,
    0,
    "",
  ]);

  // I: "Acting for …" names the account that receives/pays for the selected schedule first.
  const emptyAcct = { id: "11".repeat(32), base58: L.base58Of("11".repeat(32)), private: false, balance: "0" };
  const activeAcct = { id: "22".repeat(32), base58: L.base58Of("22".repeat(32)), private: false, balance: "5000000" };
  check("Job I I: actingForLine names the preferred receiving/paying account first instead of an empty account", [
    L.actingForLine([emptyAcct, activeAcct], {}),
    L.actingForLine([emptyAcct, activeAcct], {}, [activeAcct.id]),
    L.actingForLine([emptyAcct, activeAcct], {}, [activeAcct.base58]),
  ], [
    "Acting for " + L.short(emptyAcct.base58) + " and 1 more",
    "Acting for " + L.short(activeAcct.base58) + " and 1 more",
    "Acting for " + L.short(activeAcct.base58) + " and 1 more",
  ]);

  // ── Job J: scan progress, -32008 suppression, check token elapsed, scroll anchor, instant claim/import, holdings & intro ──
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const between = (start, end) => qml.slice(qml.indexOf(start), qml.indexOf(end));
  // 1b: Never show a red line for -32008 / "Response is too big"; only after > 60 s unreachable.
  check("Job J #1b: isResponseTooBigError and shouldShowScanProblem gate red errors cleanly", [
    L.isResponseTooBigError("getBlockRange: RPC error -32008: Response is too big"),
    L.isResponseTooBigError("The network's answer was too large."),
    L.isResponseTooBigError("Can't reach the network right now."),
    L.shouldShowScanProblem("getBlockRange: RPC error -32008: Response is too big", 1000, 120000),
    L.shouldShowScanProblem("Can't reach the network right now.", 1000, 30000),
    L.shouldShowScanProblem("Can't reach the network right now.", 1000, 61000),
    qml.includes("Logic.isResponseTooBigError(r.error)"),
    qml.includes("Logic.shouldShowScanProblem("),
  ], [true, true, false, false, false, true, true, true]);

  // 1d & 8: Progress line shows "Up to block N of M · K found, P still loading" and keeps numbers after "Stop using this folder".
  const savedScan = { to_block: 16242, tip: 16452, known: 14, pending: 38, done: false };
  check("Job J #1d/#8: scanLine and scanStatusLine show real progress and preserve numbers after Stop using this folder", [
    L.scanLine(savedScan),
    L.scanLine({ to_block: 16452, tip: 16452, known: 14, pending: 12, done: false }),
    L.scanStatusLine(null, savedScan, true, false),
    L.scanStatusLine(null, savedScan, false, false),
    L.scanStatusLine(null, null, true, false),
    L.scanStatusLine({ to_block: 16452, tip: 16452, known: 14, pending: 0, done: true }, savedScan, false, true),
    qml.includes("readonly property string scanText: Logic.scanStatusLine(scan, scanSeen, scanBusy, scanDone)"),
  ], [
    "Up to block 16,242 of 16,452 · 14 found, 38 still loading",
    "Up to block 16,452 of 16,452 · 14 found, 12 still loading",
    "Up to block 16,242 of 16,452 · 14 found, 38 still loading",
    "Up to block 16,242 of 16,452 · 14 found, 38 still loading",
    "Looking for schedules on the chain…",
    "",
    true,
  ]);

  // 2: token_setup_plan is a user read (pauses scan) and AddTokenSheet shows a live elapsed counter.
  check("Job J #2: token_setup_plan is a user read and AddTokenSheet shows an elapsed wait line", [
    L.isUserReadMethod("token_setup_plan"),
    L.checkTokenWaitLine(1000, 9000),
    qml.includes('objectName: ats.visible ? "vest.addTokenCheckWaitLine" : ""'),
    qml.includes("Logic.checkTokenWaitLine(root.addTokenSheet.checkStartedAt, root.tick)"),
  ], [true, "Checking the token on the network… Elapsed: 8 s.", true, true]);

  // 3: Scroll position stays anchored when rows grow above an open schedule sheet.
  check("Job J #3: anchoredScrollY keeps an open claim sheet stationary when rows insert above it", [
    L.anchoredScrollY(200, 104, 600, 1204),
    L.anchoredScrollY(0, 104, 600, 1204),
    L.anchoredScrollY(550, 104, 600, 1204),
    L.anchoredScrollY(200, 0, 600, 1200),
    qml.includes("id: receiveDetailCard"),
    qml.includes("Logic.anchoredScrollY(page.contentY, delta, page.height, page.contentHeight)"),
  ], [304, 104, 604, null, true, true]);

  // 4: Wallet-folder public claim applies result immediately (including explicit claimable/locked or fallbackAmount)
  //    and readChain guards against older pre-claim list responses with listGen.
  const sched120 = {
    id: 9,
    address: "bb".repeat(32),
    token: "00".repeat(32),
    total: "120",
    total_display: "120 LEZ",
    claimed: "0",
    claimed_display: "0 LEZ",
    claimable: "120",
    claimable_display: "120 LEZ",
    locked: "0",
    locked_display: "0 LEZ",
    mine: { beneficiary: true },
  };
  const updatedDirect = L.applyClaimResultToSchedules([sched120], "9", {
    amount: "120",
    claimed_total: "120",
    claimed_total_display: "120 LEZ",
    claimable: "0",
    claimable_display: "0 LEZ",
    locked: "0",
    locked_display: "0 LEZ",
  }, 0);
  const updatedResumed = L.applyClaimResultToSchedules([sched120], "9", {
    resumed: true,
    fallbackAmount: "120",
  }, 0);
  check("Job J #4: applyClaimResultToSchedules updates immediately and readChain drops stale list replies via listGen", [
    updatedDirect[0].claimed,
    updatedDirect[0].claimable,
    updatedDirect[0].locked,
    L.receiveCategory(updatedDirect[0]),
    updatedResumed[0].claimed,
    updatedResumed[0].claimable,
    qml.includes("property int listGen: 0"),
    qml.includes("if (lGen !== root.listGen) return"),
    between("function applyImmediateClaimUpdate(", "function startWalletSend(").includes("listGen += 1"),
  ], ["120", "0", "0", "closed", "120", "0", true, true, true]);

  // 5: upsertScheduleRow inserts the imported schedule immediately BEFORE say() in doImport.
  const importedRaw = {
    id: 12,
    address: "cc".repeat(32),
    address_base58: L.base58Of("cc".repeat(32)),
    creator: "11".repeat(32),
    beneficiary: "22".repeat(32),
    token: "00".repeat(32),
    total: "500",
    total_display: "500 LEZ",
    claimed: "0",
    claimed_display: "0 LEZ",
    claimable: "500",
    claimable_display: "500 LEZ",
    locked: "0",
    locked_display: "0 LEZ",
    kind: { type: "linear", start: 0, end: 100 },
    mine: { beneficiary: true },
  };
  const afterUpsert = L.upsertScheduleRow([sched120], importedRaw);
  const afterReplace = L.upsertScheduleRow(afterUpsert, Object.assign({}, importedRaw, { claimed: "500", claimable: "0" }));
  const doImportFn = between("function doImport()", "// ── Claiming");
  check("Job J #5: upsertScheduleRow inserts immediately and doImport inserts before say()", [
    afterUpsert.length,
    afterUpsert[1].id,
    afterUpsert[1].kind,
    afterReplace.length,
    afterReplace[1].claimed,
    doImportFn.indexOf("applyImportedSchedule(r)") >= 0 && doImportFn.indexOf("applyImportedSchedule(r)") < doImportFn.indexOf("say(Logic.importResultLine("),
  ], [2, 12, "linear", 2, "500", true]);

  // 6: Pay-page token holdings show last known holdings + small "Updating…" note on refresh.
  check("Job J #6: tokenHoldingsStatusLine shows Updating… over known holdings and Reading… only initially", [
    L.tokenHoldingsStatusLine(true, false, ""),
    L.tokenHoldingsStatusLine(true, true, ""),
    L.tokenHoldingsStatusLine(false, true, ""),
    L.tokenHoldingsStatusLine(false, true, "timeout"),
    qml.includes("Logic.tokenHoldingsStatusLine(root.tokenHoldingsLoading, root.tokenHoldingsLoaded, root.tokenHoldingsError)"),
  ], ["Reading tokens held by your accounts…", "Updating…", "", "Couldn't read token holdings: timeout", true]);

  // 7: Add token sheet intro hides the 1-transaction set-up text once an existing account is found.
  check("Job J #7: addTokenIntroLine keeps pre-check copy and hides it once alreadyReady is true", [
    L.addTokenIntroLine(null).includes("sets up your fixed receive account for it in 1 transaction"),
    L.addTokenIntroLine({ alreadyReady: false }).includes("sets up your fixed receive account for it in 1 transaction"),
    L.addTokenIntroLine({ alreadyReady: true }),
    qml.includes("Logic.addTokenIntroLine(ats.view)"),
  ], [true, true, "", true]);
}

// ── Job K: Multi-owner fixed accounts, Tokens list, pending note, timing, stale line, Add by code ─
{
  const OWNER_D = "d1".repeat(32);
  const OWNER_R = "e2".repeat(32);
  const ORD_O = "f3".repeat(32);
  const ATA_D = "a1".repeat(32);
  const ATA_R = "b2".repeat(32);
  const TOK_NAMES = "c4".repeat(32);
  const OWNER_D_B58 = L.base58Of(OWNER_D);
  const OWNER_R_B58 = L.base58Of(OWNER_R);
  const ORD_O_B58 = L.base58Of(ORD_O);
  const ATA_D_B58 = L.base58Of(ATA_D);
  const ATA_R_B58 = L.base58Of(ATA_R);
  const TOK_NAMES_B58 = L.base58Of(TOK_NAMES);
  const TX_SETUP = "9f8e7d6c5b4a39281716151413121110fedcba98";

  const schedR = L.fromModule({
    id: 42,
    kind: { type: "linear", start: 0, end: 1000 },
    creator: OWNER_D,
    beneficiary: OWNER_R,
    token: TOK_NAMES,
    token_base58: TOK_NAMES_B58,
    token_name: "Names",
    total: "180",
    claimed: "0",
    claimable: "180",
    locked: "0",
    mine: { beneficiary: true },
  });
  const schedD = L.fromModule({
    id: 43,
    kind: { type: "linear", start: 0, end: 1000 },
    creator: OWNER_R,
    beneficiary: OWNER_D,
    token: TOK_NAMES,
    token_base58: TOK_NAMES_B58,
    token_name: "Names",
    total: "250",
    claimed: "0",
    claimable: "250",
    locked: "0",
    mine: { beneficiary: true },
  });

  const holdingAtaD = {
    account: ATA_D,
    account_base58: ATA_D_B58,
    definition: TOK_NAMES_B58,
    definition_hex: TOK_NAMES,
    name: "Names",
    symbol: "Names",
    decimals: 0,
    balance: "250",
    balance_display: "250 Names",
    is_ata: true,
    owner: OWNER_D,
    owner_base58: OWNER_D_B58,
  };
  const holdingAtaRZero = {
    account: ATA_R,
    account_base58: ATA_R_B58,
    definition: TOK_NAMES_B58,
    definition_hex: TOK_NAMES,
    name: "Names",
    symbol: "Names",
    decimals: 0,
    balance: "0",
    balance_display: "0 Names",
    is_ata: true,
    owner: OWNER_R,
    owner_base58: OWNER_R_B58,
  };
  const holdingAtaR180 = Object.assign({}, holdingAtaRZero, {
    balance: "180",
    balance_display: "180 Names",
  });
  const holdingOrd = {
    account: ORD_O,
    account_base58: ORD_O_B58,
    definition: TOK_NAMES_B58,
    definition_hex: TOK_NAMES,
    name: "Names",
    symbol: "Names",
    decimals: 0,
    balance: "50",
    balance_display: "50 Names",
    is_ata: false,
  };
  const ownerlessAta = Object.assign({}, holdingAtaD, { owner: "", owner_base58: "" });

  const pendingSetupR = {
    job: "ws-9",
    pendingStart: false,
    kind: "add_token",
    scheduleId: "42",
    definition: TOK_NAMES_B58,
    owner: OWNER_R_B58,
    account: ATA_R_B58,
    txHash: TX_SETUP,
  };
  const pendingSetupRNoTx = Object.assign({}, pendingSetupR, { txHash: "" });

  // 1: Two owners in one wallet — D's fixed account is NEVER shown or chosen for R; while R's
  // set-up is pending, shows "Your Names account (<R's ATA>) is being set up · transaction <short>."
  const statusRBefore = L.receiverTokenStatus(schedR, [holdingAtaD], true, [], "wallet", false, {}, true, null);
  const statusRPending = L.receiverTokenStatus(schedR, [holdingAtaD], true, [], "wallet", false, {}, true, pendingSetupR);
  const statusRPendingNoTx = L.receiverTokenStatus(schedR, [holdingAtaD], true, [], "wallet", false, {}, true, pendingSetupRNoTx);
  const statusDWhileRPending = L.receiverTokenStatus(schedD, [holdingAtaD], true, [], "wallet", false, {}, true, pendingSetupR);
  const detailRPending = L.ownDestinationDetail(schedR, [holdingAtaD], true, false, {}, [], "wallet", true, pendingSetupR);
  const detailRAfterZero = L.ownDestinationDetail(schedR, [holdingAtaD, holdingAtaRZero], true, false, {}, [], "wallet", true, null);
  const detailRAfter180 = L.ownDestinationDetail(schedR, [holdingAtaD, holdingAtaR180], true, false, {}, [], "wallet", true, null);

  check("Job K #1: another owner's fixed account is never shown/used for R; pending set-up shows R's fixed account and tx", [
    L.findTokenHoldingForSchedule(schedR, [holdingAtaD]),
    L.findTokenHoldingForSchedule(schedR, [ownerlessAta]),
    L.findTokenHoldingForSchedule(schedD, [holdingAtaD]).account_base58,
    L.findTokenHoldingForSchedule(schedR, [holdingAtaD, holdingOrd]).account_base58,
    statusRBefore.needsSetup,
    statusRBefore.destAccount,
    statusRPending.setupPending,
    statusRPending.ready,
    statusRPending.line,
    statusRPendingNoTx.line,
    statusDWhileRPending.destAccount,
    statusDWhileRPending.line,
    detailRPending,
    detailRAfterZero,
    detailRAfter180,
  ], [
    null,
    null,
    ATA_D_B58,
    ORD_O_B58,
    true,
    "",
    true,
    false,
    "Your Names account (" + L.short(ATA_R_B58) + ") is being set up · transaction " + L.short(TX_SETUP) + ".",
    "Your Names account (" + L.short(ATA_R_B58) + ") is being set up…",
    ATA_D_B58,
    "Public claims go to your Names account (" + L.short(ATA_D_B58) + ").",
    L.short(ATA_R_B58) + " · being set up · transaction " + L.short(TX_SETUP),
    L.short(ATA_R_B58) + " · set up, empty",
    L.short(ATA_R_B58) + " · holds 180 Names",
  ]);

  // 2: Settings -> Tokens lists EVERY fixed account (with its owner) + ordinary accounts, shows
  // real balances, and says "set up, empty" (never "holds" / "held") at 0.
  const twoOwnersChoices = L.payTokenChoices([holdingAtaD, holdingAtaR180, holdingOrd], [], "wallet");
  const twoOwnersLines = L.settingsTokenAccountLines(twoOwnersChoices[0], {});
  const withZeroChoices = L.payTokenChoices([holdingAtaD, holdingAtaRZero], [], "wallet");
  const withZeroLines = L.settingsTokenAccountLines(withZeroChoices[0], {});
  const emptyAddedChoices = L.payTokenChoices([], [{ definition: TOK_NAMES_B58, name: "Names", symbol: "Names", decimals: 0 }], "wallet");
  check("Job K #2: Settings -> Tokens lists every owner's fixed account and ordinary accounts; never says holds at 0", [
    twoOwnersChoices.length,
    twoOwnersLines,
    withZeroLines,
    L.settingsTokenAccountLines(emptyAddedChoices[0], {}),
    L.payTokenChoiceDetail(withZeroChoices[0]),
    L.payTokenChoiceDetail(L.payTokenChoices([holdingAtaRZero], [], "wallet")[0]),
    L.holdingBalanceClause(holdingAtaRZero),
    L.holdingBalanceClause(holdingAtaR180),
  ], [
    1,
    [
      "Names · held by " + L.short(OWNER_D_B58) + ": 250 (fixed account " + L.short(ATA_D_B58) + ")",
      "held by " + L.short(OWNER_R_B58) + ": 180 (fixed account " + L.short(ATA_R_B58) + ")",
      "held by " + L.short(ORD_O_B58) + ": 50 (ordinary account)",
    ],
    [
      "Names · held by " + L.short(OWNER_D_B58) + ": 250 (fixed account " + L.short(ATA_D_B58) + ")",
      L.short(OWNER_R_B58) + ": set up, empty (fixed account " + L.short(ATA_R_B58) + ")",
    ],
    ["Not set up yet"],
    "Fixed account · 250 Names",
    "Fixed account · set up, empty",
    "set up, empty",
    "holds 180 Names",
  ]);

  // 3: One-line note on the schedule next to the greyed button while any send is pending.
  check("Job K #3: schedulePendingSendNote explains why the button is greyed for set-up, claim, transfer, and private proof", [
    L.schedulePendingSendNote(schedR, pendingSetupR, null),
    L.schedulePendingSendNote(schedR, pendingSetupRNoTx, null),
    L.schedulePendingSendNote(schedR, { job: "ws-10", kind: "claim", txHash: TX_SETUP }, null),
    L.schedulePendingSendNote(schedR, { job: "ws-11", kind: "transfer", txHash: TX_SETUP }, null),
    L.schedulePendingSendNote(schedR, null, { job: "pc-1", txHash: "" }),
    L.schedulePendingSendNote(schedR, null, { job: "pc-1", txHash: TX_SETUP }),
    L.schedulePendingSendNote(schedR, null, null),
  ], [
    "Set-up sent · transaction " + L.short(TX_SETUP) + " · waiting for the network. Vest continues by itself.",
    "Set-up in progress · preparing and signing… Vest continues by itself.",
    "Claim sent · transaction " + L.short(TX_SETUP) + " · waiting for the network. Vest continues by itself.",
    "Transfer sent · transaction " + L.short(TX_SETUP) + " · waiting for the network. Vest continues by itself.",
    "Private claim proving on this computer… Vest continues by itself.",
    "Private claim sent · transaction " + L.short(TX_SETUP) + " · waiting for the network. Vest continues by itself.",
    "",
  ]);

  // 4: "Preparing and signing… (about 30 s)" from second 0, then "Sent · transaction …" with one
  // consistent "10+ minutes on this network" wording everywhere.
  const prepLine = L.walletSendingLine(1000, 1000, "", "", "");
  const sentWaitLine = L.walletSendingLine(1000, 35000, "", "", TX_SETUP);
  const namesSentProg = L.writeProgress({ state: "sent", tx: TX_SETUP }, "the claim");
  const guideRecv = L.guideSteps("receive", 4);
  check("Job K #4: Preparing and signing from second 0, then Sent with consistent '10+ minutes on this network' wording", [
    prepLine,
    sentWaitLine.includes("Sent · transaction " + L.short(TX_SETUP)),
    sentWaitLine.includes(L.NETWORK_WAIT_TIME),
    namesSentProg.line.includes(L.NETWORK_WAIT_TIME),
    guideRecv[4].detail.includes(L.NETWORK_WAIT_TIME),
    !prepLine.includes("few minutes"),
  ], [
    "Preparing and signing… (about 30 s). Elapsed: 0 s.",
    true,
    true,
    true,
    true,
    true,
  ]);

  // 5: Stale "…Checking the claim…" line is cleared once the check finishes.
  check("Job K #5: shouldClearClaimCheckStatus clears stale 'Checking the claim…' lines and errors, keeps completed receipts", [
    L.shouldClearClaimCheckStatus("Set up your Names account (EZ66…1234) · transaction abcd…9876. Checking the claim…", false),
    L.shouldClearClaimCheckStatus("Your fixed Names account is set up. Checking the claim…", false),
    L.shouldClearClaimCheckStatus("Some error", true),
    L.shouldClearClaimCheckStatus("Claimed 180 Names · transaction abcd…9876.", false),
    L.shouldClearClaimCheckStatus("", false),
  ], [true, true, true, false, false]);

  // 6: "Add a schedule by code" shown on every list page (Claimable, Unvested, Paying out), never Settings or when chain closed.
  check("Job K #6: addScheduleByCodeShown is true on Claimable, Unvested, and Paying out when chain is open", [
    L.addScheduleByCodeShown("claimable", true),
    L.addScheduleByCodeShown("unvested", true),
    L.addScheduleByCodeShown("pay", true),
    L.addScheduleByCodeShown("settings", true),
    L.addScheduleByCodeShown("claimable", false),
    L.addScheduleByCodeShown("unvested", false),
  ], [true, true, true, false, false, false]);
}

// ── Job L: Large-wallet responsiveness, no blanking on wallet open, 60 s user-read timeout,
//           separate earlier scan line, long row wrapping, stable "Acting for …" ─────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const between = (start, end) => qml.slice(qml.indexOf(start), qml.indexOf(end));

  // Item 1 (JS side): list and show are interactive user reads alongside token_setup_plan and pre_claim_summary.
  check("Job L #1: isUserReadMethod prioritizes token_setup_plan, pre_claim_summary, list, show, and token_holdings over discover", [
    L.isUserReadMethod("token_setup_plan"),
    L.isUserReadMethod("pre_claim_summary"),
    L.isUserReadMethod("list"),
    L.isUserReadMethod("show"),
    L.isUserReadMethod("token_holdings"),
    L.isUserReadMethod("discover"),
  ], [true, true, true, true, true, false]);

  // Item 2: Opening a wallet on top of read-only schedules keeps them visible while accounts load
  // and immediately re-labels / filters them when wallet accounts arrive (never blanking to []).
  const W1 = "11".repeat(32);
  const W2 = "22".repeat(32);
  const OTHER = "99".repeat(32);
  const SADDR1 = "FTCR7N11111111111111111111111111111111111CCa";
  const SADDR2 = "GUDR8P22222222222222222222222222222222222DDb";
  const roMine = L.fromModule({
    id: SADDR1,
    address: "aa".repeat(32),
    address_base58: SADDR1,
    read_only: true,
    creator: OTHER,
    beneficiary: W1,
    cancel_authority: OTHER,
    milestone_authority: OTHER,
    token: "00".repeat(32),
    total: "100",
    claimed: "0",
    claimable: "100",
    kind: { type: "linear", start: 0, end: 10 },
    mine: { beneficiary: false, creator: false, cancel_authority: false, milestone_authority: false },
  });
  const roOther = L.fromModule({
    id: SADDR2,
    address: "bb".repeat(32),
    address_base58: SADDR2,
    read_only: true,
    creator: OTHER,
    beneficiary: OTHER,
    cancel_authority: OTHER,
    milestone_authority: OTHER,
    token: "00".repeat(32),
    total: "200",
    claimed: "0",
    claimable: "200",
    kind: { type: "linear", start: 0, end: 10 },
    mine: { beneficiary: false, creator: false, cancel_authority: false, milestone_authority: false },
  });
  const roList = [roMine, roOther];
  const relabeled = L.relabelSchedulesForWallet(roList, [{ id: W1, base58: L.base58Of(W1), private: false }]);
  const walletList = [Object.assign({}, relabeled[0], { id: 7, read_only: false })];
  check("Job L #2: opening a wallet keeps read-only rows visible until accounts arrive, then re-labels and filters without blanking", [
    L.visibleSchedules(roList, "claimable", false, false).length,
    // Wallet just opened (hasSigner=true) before accounts loaded: list does NOT blank to 0!
    L.visibleSchedules(roList, "claimable", true, false).length,
    L.visibleRecipientSchedules(roList, true, false).length,
    L.visibleMenuItems(roList, true, false)[0].count,
    // Once wallet accounts arrive, relabelSchedulesForWallet marks mine and filters cleanly:
    relabeled[0].mine.beneficiary,
    relabeled[1].mine.beneficiary,
    L.visibleSchedules(relabeled, "claimable", true, true).length,
    L.visibleMenuItems(relabeled, true, true)[0].count,
    // When list() replaces base58 read-only id with numeric id, selection follows by address_base58:
    L.findScheduleMatch(walletList, SADDR1, SADDR1).id,
    qml.includes("Logic.relabelSchedulesForWallet(schedules, accounts)"),
    qml.includes("Logic.visibleSchedules(schedules, \"claimable\", hasSigner, accountsLoaded, pendingClaimState)"),
  ], [2, 2, 2, 2, true, false, 1, 1, 7, true, true]);

  // Item 3: 60 s timeout watchdog for user reads + receiverTokenStatus recovers from timeout with button enabled.
  const pendingReads = {
    "1": { id: "1", method: "token_holdings", startedAt: 1000, timeout: 60000 },
    "2": { id: "2", method: "pre_claim_summary", startedAt: 20000, timeout: 60000 },
    "3": { id: "3", method: "check_token", startedAt: 1000, timeout: 30000 },
  };
  const TOK_N = "c4".repeat(32);
  const tokSched = L.fromModule({
    id: 5,
    beneficiary: W1,
    token: TOK_N,
    token_base58: L.base58Of(TOK_N),
    token_name: "Names",
    kind: { type: "linear", start: 0, end: 10 },
    claimable: "100",
    mine: { beneficiary: true },
  });
  const recvLoading = L.receiverTokenStatus(tokSched, [], false, [], "wallet", false, {}, true, null, "");
  const recvTimedOut = L.receiverTokenStatus(tokSched, [], false, [], "wallet", false, {}, true, null, L.USER_READ_TIMEOUT_LINE);
  check("Job L #3: 60 s user-read timer expires stalled reads and receiverTokenStatus stops endless Checking… with button enabled", [
    L.USER_READ_TIMEOUT_MS,
    L.USER_READ_TIMEOUT_LINE,
    L.expiredUserReadIds(pendingReads, 30999),
    L.expiredUserReadIds(pendingReads, 31000),
    L.expiredUserReadIds(pendingReads, 60999),
    L.expiredUserReadIds(pendingReads, 61000),
    L.expiredUserReadIds(pendingReads, 80000),
    L.userReadErrorText({ ok: false, timeout: true, error: "raw" }),
    L.userReadErrorText({ ok: false, unclear: true, error: "No answer from module" }),
    L.userReadErrorText({ ok: false, error: "timed out waiting" }),
    recvLoading.loading,
    recvLoading.ready,
    recvLoading.line,
    recvTimedOut.loading,
    recvTimedOut.error,
    recvTimedOut.ready,
    recvTimedOut.line,
    qml.includes("id: userReadTimeoutTimer"),
    qml.includes("Logic.expiredUserReadIds(pendingUserReads, nowMs, Logic.USER_READ_TIMEOUT_MS)"),
    qml.includes('objectName: "vest.receiverTokenRetryLink"'),
  ], [
    60000,
    "The network did not answer. Try again.",
    [],
    ["3"],
    ["3"],
    ["1", "3"],
    ["1", "2", "3"],
    "The network did not answer. Try again.",
    "The network did not answer. Try again.",
    "The network did not answer. Try again.",
    true,
    false,
    "Checking your wallet for a Names account…",
    false,
    true,
    true,
    "The network did not answer. Try again.",
    true,
    true,
    true,
  ]);

  // Item 4: Headline scan line is always the current deployment; earlier deployment is a second, smaller line only while scanning.
  const scanCurAtTipEarlierBusy = {
    done: false,
    from_block: 16532,
    to_block: 16532,
    tip: 16532,
    known: 204,
    pending: 0,
    own_done: true,
    own_known: 204,
    own_pending: 0,
    earlier: [{ program: "H4", from_block: 2690, to_block: 5410, tip: 16532, done: false, known: 0, pending: 2 }],
  };
  const scanBothDone = Object.assign({}, scanCurAtTipEarlierBusy, {
    done: true,
    earlier: [{ program: "H4", from_block: 2690, to_block: 16532, done: true, known: 0, pending: 0 }],
  });
  check("Job L #4: headline scan line stays on current deployment; earlier deployment has its own smaller line only while scanning", [
    L.scanLine(scanCurAtTipEarlierBusy),
    L.scanLine(scanCurAtTipEarlierBusy).includes("earlier Vest"),
    L.earlierScanLine(scanCurAtTipEarlierBusy),
    L.earlierScanStatusLine(scanCurAtTipEarlierBusy, null, false),
    L.earlierScanLine(scanBothDone),
    L.earlierScanStatusLine(scanBothDone, scanCurAtTipEarlierBusy, true),
    qml.includes('objectName: "vest.earlierScanStatus"'),
    qml.includes("font.pixelSize: look.px(12)"),
  ], [
    "Up to block 16,532 of 16,532 · 204 found",
    false,
    "Earlier Vest: up to block 5,410 of 16,532 · 0 found, 2 still loading",
    "Earlier Vest: up to block 5,410 of 16,532 · 0 found, 2 still loading",
    "",
    "",
    true,
    true,
  ]);

  // Item 5: Long schedule rows wrap cleanly without eliding amount/payer, and read-only rows don't duplicate a 44-char address.
  const roLong = L.fromModule({
    id: SADDR1,
    address_base58: SADDR1,
    read_only: true,
    kind: { type: "linear", start: 0, end: 10 },
    token: TOK_N,
    token_base58: L.base58Of(TOK_N),
    token_name: "Names",
    total: "137",
    total_display: "137 Names",
    creator: W1,
  });
  const choiceBlock = between("component Choice: Rectangle", "component ChoiceInline");
  check("Job L #5: Choice wraps long schedule labels without eliding and read-only rows shorten their address once", [
    L.scheduleName(roLong),
    L.scheduleHeading(roLong),
    L.scheduleTitle(roLong),
    choiceBlock.includes("wrapMode: Text.WrapAtWordBoundaryOrAnywhere"),
    choiceBlock.includes("elide: Text.ElideNone"),
    choiceBlock.includes("Text.ElideRight"),
    choiceBlock.includes("maximumLineCount:"),
  ], [
    "Schedule FTCR7N…1CCa",
    "Schedule FTCR7N…1CCa",
    "Schedule FTCR7N…1CCa · evenly · 137 Names",
    true,
    true,
    false,
    false,
  ]);

  // Item 6: "Acting for …" stays pinned to the wallet's chosen/default account until the user changes it.
  const acctA = { id: W1, base58: L.base58Of(W1), private: false, balance: "100" };
  const acctB = { id: W2, base58: L.base58Of(W2), private: false, balance: "200" };
  const acctC = { id: OTHER, base58: L.base58Of(OTHER), private: false, balance: "300" };
  const refreshedShuffled = L.stabilizeAccountOrder([acctA, acctB], [acctB, acctC, Object.assign({}, acctA, { balance: "999" })]);
  const actingForBlock = between("readonly property string actingForText:", "readonly property string newText:");
  check("Job L #6: Acting for stays on wallet chosen/default account across selection changes and account refreshes", [
    refreshedShuffled.map(a => a.id),
    refreshedShuffled[0].balance,
    L.actingForLine(refreshedShuffled, {}, [acctA.id]),
    L.actingForLine(refreshedShuffled, {}, [acctB.id]),
    actingForBlock.includes("selected.beneficiary"),
    actingForBlock.includes("cCreator ? [cCreator] : []"),
    qml.includes("accounts = Logic.stabilizeAccountOrder(accounts, list || [])"),
  ], [
    [W1, W2, OTHER],
    "999",
    "Acting for " + L.short(acctA.base58) + " and 2 more",
    "Acting for " + L.short(acctB.base58) + " and 2 more",
    false,
    true,
    true,
  ]);
}

// ── Job M: round-6 fixes (tip-following with wallet open, per-beneficiary destination, Settings → Tokens,
//    ordinary-account wording, stay on Claimable with Finished link, pending claim row status) ──
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const between = (start, end) => qml.slice(qml.indexOf(start), qml.indexOf(end));
  const TOK_N = "99".repeat(32);
  const TOK_N_B58 = L.base58Of(TOK_N);
  const OWNER_A = "11".repeat(32), OWNER_B = "22".repeat(32), OWNER_C = "33".repeat(32);
  const ATA_A = "aa".repeat(32), ATA_B = "bb".repeat(32), ORD_A = "cc".repeat(32);

  // Item 1: Tip-following keeps firing with a wallet open after scanDone; deferred ticks resume even when scanDone is true.
  const scanTimerBlock = between("id: scanTimer", "id: scanRetryTimer");
  check("Job M #1: tip-following timer repeats with wallet open and resumes deferred ticks after scanDone", [
    L.SCAN_FOLLOW_INTERVAL_MS <= 30000,
    L.scanTimerAction({ chainOpen: true, scanBusy: false, walletWriting: false, userReadsInFlight: 0 }),
    L.scanTimerAction({ chainOpen: true, scanBusy: false, walletWriting: false, userReadsInFlight: 1 }),
    L.scanTimerAction({ chainOpen: true, scanBusy: false, walletWriting: true, userReadsInFlight: 0 }),
    L.scanTimerAction({ chainOpen: false, scanBusy: false, walletWriting: false, userReadsInFlight: 0 }),
    L.scanResumeAction({ chainOpen: true, scanStarted: true, scanBusy: false, scanDone: true, scanDeferred: true, walletWriting: false, userReadsInFlight: 0 }),
    L.scanResumeAction({ chainOpen: true, scanStarted: true, scanBusy: false, scanDone: true, scanDeferred: false, walletWriting: false, userReadsInFlight: 0 }),
    L.scanResumeAction({ chainOpen: true, scanStarted: true, scanBusy: false, scanDone: true, scanDeferred: true, walletWriting: false, userReadsInFlight: 1 }),
    L.scanResumeAction({ chainOpen: true, scanStarted: true, scanBusy: false, scanDone: false, scanDeferred: false, walletWriting: false, userReadsInFlight: 0 }),
    scanTimerBlock.includes("interval: Logic.SCAN_FOLLOW_INTERVAL_MS"),
    scanTimerBlock.includes("repeat: true"),
    scanTimerBlock.includes("running: root.chainOpen && root.scanStarted && root.scanDone && !root.scanBusy && root.scanFailures === 0"),
    scanTimerBlock.indexOf("root.discoverOnce()") >= 0 && scanTimerBlock.indexOf("root.discoverOnce()") < scanTimerBlock.indexOf("root.refreshBalances()"),
  ], [
    true,
    { run: true, defer: false },
    { run: false, defer: true },
    { run: false, defer: true },
    { run: false, defer: false },
    "next",
    "none",
    "none",
    "next",
    true,
    true,
    true,
    true,
  ]);

  // Item 2: Detail text reads per-beneficiary destination from token_setup_plan; never falsely says "no account" before chain answers.
  const schedNames = L.fromModule({
    id: 42,
    beneficiary: OWNER_A,
    creator: OWNER_B,
    kind: { type: "linear", start: 0, end: 10 },
    token: TOK_N,
    token_base58: TOK_N_B58,
    token_name: "Names",
    total: "11",
    claimed: "0",
    claimable: "11",
    locked: "0",
    mine: { beneficiary: true },
  });
  const pendingPlan = { loaded: false, loading: true, ready: false, error: "" };
  const readyOrdPlan = {
    loaded: true,
    loading: false,
    ready: true,
    error: "",
    needs_setup: false,
    account: L.base58Of(ORD_A),
    account_hex: ORD_A,
    owner: L.base58Of(OWNER_A),
    owner_hex: OWNER_A,
    is_ata: false,
    balance: "391",
    balance_display: "391 Names",
  };
  const missingPlan = {
    loaded: true,
    loading: false,
    ready: false,
    error: "",
    needs_setup: true,
    account: L.base58Of(ATA_A),
    account_hex: ATA_A,
    owner: L.base58Of(OWNER_A),
    owner_hex: OWNER_A,
    is_ata: true,
  };
  const errPlan = { loaded: false, loading: false, ready: false, error: "Could not reach the network." };
  const stPending = L.receiverTokenStatus(
    schedNames,
    L.holdingsWithDestPlan(schedNames, [], pendingPlan),
    L.isDestPlanLoaded(schedNames, pendingPlan, true),
    [], "wallet", false, {}, true, null,
    L.destPlanError(schedNames, pendingPlan, ""),
  );
  const stReady = L.receiverTokenStatus(
    schedNames,
    L.holdingsWithDestPlan(schedNames, [], readyOrdPlan),
    L.isDestPlanLoaded(schedNames, readyOrdPlan, true),
    [], "wallet", false, {}, true, null,
    L.destPlanError(schedNames, readyOrdPlan, ""),
  );
  const stMissing = L.receiverTokenStatus(
    schedNames,
    L.holdingsWithDestPlan(schedNames, [], missingPlan),
    L.isDestPlanLoaded(schedNames, missingPlan, true),
    [], "wallet", false, {}, true, null,
    L.destPlanError(schedNames, missingPlan, ""),
  );
  const stErr = L.receiverTokenStatus(
    schedNames,
    L.holdingsWithDestPlan(schedNames, [], errPlan),
    L.isDestPlanLoaded(schedNames, errPlan, true),
    [], "wallet", false, {}, true, null,
    L.destPlanError(schedNames, errPlan, ""),
  );
  check("Job M #2: per-beneficiary destination waits for token_setup_plan and never falsely says 'no account'", [
    L.receiverDestKey(schedNames),
    stPending.ready,
    stPending.line,
    stPending.line.includes("don't have"),
    stReady.ready,
    stReady.needsAddToken,
    stReady.line,
    stMissing.ready,
    stMissing.line,
    stErr.error,
    L.ownDestinationDetail(schedNames, L.holdingsWithDestPlan(schedNames, [], pendingPlan), L.isDestPlanLoaded(schedNames, pendingPlan, true), false, {}, [], "wallet", true, null),
    L.ownDestinationDetail(schedNames, L.holdingsWithDestPlan(schedNames, [], readyOrdPlan), L.isDestPlanLoaded(schedNames, readyOrdPlan, true), false, {}, [], "wallet", true, null),
    qml.includes("ensureReceiverDest(selected, false)"),
    qml.includes("retryReceiverToken()"),
  ], [
    L.base58Of(OWNER_A) + ":" + TOK_N_B58,
    false,
    "Checking your wallet for a Names account…",
    false,
    true,
    false,
    "Public claims go to your Names account (" + L.short(L.base58Of(ORD_A)) + ").",
    true,
    "You don't have a Names account yet. Press Check claim to set up your fixed Names account (one approval), then claim.",
    true,
    "Checking…",
    L.short(L.base58Of(ORD_A)) + " · holds 391 Names",
    true,
    true,
  ]);

  // Items 3 & 4: Settings → Tokens shows every owner's accounts (even through QML QVariantList where Array.isArray === false),
  // never shows "unknown owner", and keeps Settings and detail balances in sync after a claim.
  const holdingOrd = {
    account: ORD_A,
    account_base58: L.base58Of(ORD_A),
    definition: TOK_N_B58,
    definition_hex: TOK_N,
    name: "Names",
    symbol: "Names",
    decimals: 0,
    balance: "391",
    balance_display: "391 Names",
    is_ata: false,
  };
  const holdingAtaA = {
    account: ATA_A,
    account_base58: L.base58Of(ATA_A),
    owner: OWNER_A,
    owner_base58: L.base58Of(OWNER_A),
    definition: TOK_N_B58,
    definition_hex: TOK_N,
    name: "Names",
    symbol: "Names",
    decimals: 0,
    balance: "261",
    balance_display: "261 Names",
    is_ata: true,
  };
  const holdingAtaB = {
    account: ATA_B,
    account_base58: L.base58Of(ATA_B),
    owner: OWNER_B,
    owner_base58: L.base58Of(OWNER_B),
    definition: TOK_N_B58,
    definition_hex: TOK_N,
    name: "Names",
    symbol: "Names",
    decimals: 0,
    balance: "180",
    balance_display: "180 Names",
    is_ata: true,
  };
  const twoOwnersChoices = L.payTokenChoices([holdingAtaA, holdingAtaB], [], null);
  // Simulate Qt/QML QVariantList where Array.isArray(list) === false.
  const qmlRowTwoOwners = Object.assign({}, twoOwnersChoices[0], {
    ataHoldings: { 0: holdingAtaA, 1: holdingAtaB, length: 2 },
    ordinaryHoldings: { length: 0 },
  });
  const linesTwoOwners = L.settingsTokenAccountLines(qmlRowTwoOwners, {});
  const bigWalletChoices = L.payTokenChoices([holdingOrd, holdingAtaA], [], null);
  const qmlRowBigWallet = Object.assign({}, bigWalletChoices[0], {
    // Even if QML drops nested arrays completely, passing allHoldings OR using ataOwner fallback recovers every owner!
    ataHoldings: null,
    ordinaryHoldings: null,
  });
  const linesBigWallet = L.settingsTokenAccountLines(qmlRowBigWallet, {}, [holdingOrd, holdingAtaA]);
  const linesBigWalletFallback = L.settingsTokenAccountLines(qmlRowBigWallet, {});
  // Balance sync after claim: token_setup_plan returns 402 Names -> merged into holdings AND holdings update syncs destCache.
  const mergedAfterPlan = L.mergeResolvedHolding(
    [holdingOrd, holdingAtaA],
    Object.assign({}, readyOrdPlan, { definition_hex: TOK_N, definition: TOK_N_B58, token_name: "Names", balance: "402", balance_display: "402 Names" }),
  );
  const syncedCache = L.syncDestCacheFromHoldings(
    { [L.base58Of(OWNER_A) + ":" + TOK_N_B58]: readyOrdPlan },
    [Object.assign({}, holdingOrd, { balance: "413", balance_display: "413 Names" })],
  );
  check("Job M #3 & #4: Settings → Tokens lists every owner without 'unknown owner' and keeps balances fresh and in sync", [
    linesTwoOwners.length,
    linesTwoOwners[0].includes("261") && linesTwoOwners[1].includes("180"),
    linesTwoOwners.every((l) => !l.includes("unknown owner")),
    linesBigWallet.length,
    linesBigWallet[0].includes(L.short(L.base58Of(OWNER_A))) && linesBigWallet[0].includes("fixed account"),
    linesBigWallet[1].includes(L.short(L.base58Of(ORD_A))) && linesBigWallet[1].includes("ordinary account"),
    linesBigWallet.every((l) => !l.includes("unknown owner")),
    linesBigWalletFallback.every((l) => !l.includes("unknown owner")),
    mergedAfterPlan.find((h) => h.account === ORD_A).balance,
    syncedCache[L.base58Of(OWNER_A) + ":" + TOK_N_B58].balance,
    qml.includes("Logic.settingsTokenAccountLines(tokRow.modelData, root.names, root.tokenHoldings)"),
  ], [
    2,
    true,
    true,
    2,
    true,
    true,
    true,
    true,
    "402",
    "413",
    true,
  ]);

  // Item 5: Confirm sheet & result line explain when claiming to another ordinary account that already holds the token.
  const ordShort = L.short(L.base58Of(ORD_A));
  const ataShort = L.short(L.base58Of(ATA_A));
  const ownerShort = L.short(L.base58Of(OWNER_A));
  const confirmOrdOther = {
    isPrivate: false,
    isToken: true,
    isAta: false,
    tokenName: "Names",
    signer: L.base58Of(OWNER_A),
    destAccount: L.base58Of(ORD_A),
    to: "",
  };
  const confirmAtaOther = {
    isPrivate: false,
    isToken: true,
    isAta: true,
    tokenName: "Names",
    signer: L.base58Of(OWNER_A),
    destAccount: L.base58Of(ATA_A),
    to: "",
  };
  const confirmSelf = {
    isPrivate: false,
    isToken: true,
    isAta: false,
    tokenName: "Names",
    signer: L.base58Of(OWNER_A),
    destAccount: L.base58Of(OWNER_A),
    to: "",
  };
  const confirmPriv = {
    isPrivate: true,
    isToken: true,
    isAta: false,
    tokenName: "Names",
    signer: L.base58Of(OWNER_A),
    destAccount: L.base58Of(OWNER_C),
    to: "",
  };
  check("Job M #5: confirm sheet & result line name ordinary holding account when different from beneficiary", [
    L.claimSheetReceivesValue(confirmOrdOther, {}),
    L.claimSheetReceivesValue(confirmAtaOther, {}),
    L.claimSheetReceivesValue(confirmSelf, {}),
    L.claimSheetReceivesValue(confirmPriv, {}),
    L.claimResultToLabel(confirmOrdOther, {}),
    L.claimResultToLabel(confirmSelf, {}),
    L.nextLine("claim", { toLabel: L.claimResultToLabel(confirmOrdOther, {}), allClaimed: true }),
    qml.includes("value: Logic.claimSheetReceivesValue(root.confirm, root.names)"),
    qml.includes("toLabel: Logic.claimResultToLabel(c, root.names)"),
  ], [
    ordShort + ": the account in this wallet that already holds Names",
    ataShort + " (public)",
    ownerShort + " (public)",
    L.short(L.base58Of(OWNER_C)) + " (private)",
    ordShort,
    "",
    "The tokens are in " + ordShort + ". Everything is claimed.",
    true,
    true,
  ]);

  // Item 6: After a claim lands, stay on the current page and offer "See it under Finished".
  const claimedDone = L.fromModule({
    id: 42,
    beneficiary: OWNER_A,
    kind: { type: "linear", start: 0, end: 10 },
    total: "11",
    claimed: "11",
    claimable: "0",
    locked: "0",
    mine: { beneficiary: true },
  });
  check("Job M #6: stay on current page after claim and offer 'See it under Finished' link", [
    L.postClaimTab([claimedDone], "42", "claimable", true),
    L.showSeeInFinishedLink("claim", "42", false, true, "claimable", [claimedDone], true, true),
    L.showSeeInFinishedLink("claim", "42", false, true, "unvested", [claimedDone], true, true),
    L.showSeeInFinishedLink("claim", "42", true, true, "claimable", [claimedDone], true, true),
    L.showSeeInFinishedLink("claim", "42", false, false, "claimable", [claimedDone], true, true),
    qml.includes('objectName: rl.active ? "vest.resultSeeFinishedLink" : ""'),
    qml.includes('text: "See it under Finished"'),
    qml.includes("function goToFinishedSchedule(sid)"),
  ], [
    "claimable",
    true,
    false,
    false,
    false,
    true,
    true,
    true,
  ]);

  // Item 7 (refined by Job N #5): pending claim row matches the sheet — "preparing the claim"
  // before a tx id exists, then "claim sent, waiting for the network" once txHash exists.
  const schedNamesClaimable = Object.assign({}, schedNames, { claimable_display: "11 Names" });
  const otherSched = L.fromModule({
    id: 43,
    beneficiary: OWNER_A,
    kind: { type: "linear", start: 0, end: 10 },
    token: TOK_N,
    token_base58: TOK_N_B58,
    token_name: "Names",
    total: "50",
    claimed: "0",
    claimable: "50",
    claimable_display: "50 Names",
    locked: "0",
    mine: { beneficiary: true },
  });
  check("Job M #7 + Job N #5: pending claim row shows 'preparing the claim' until txHash, then 'claim sent, waiting for the network'", [
    L.rowState(schedNamesClaimable),
    L.rowState(schedNamesClaimable, { walletSendJob: { kind: "claim", scheduleId: "42", pendingStart: true } }),
    L.rowState(schedNamesClaimable, { walletSendJob: { kind: "claim", scheduleId: "42", job: "j1", txHash: "" } }),
    L.rowState(schedNamesClaimable, { walletSendJob: { kind: "claim", scheduleId: "42", job: "j1", txHash: "a09ad2801065b847" } }),
    L.rowState(otherSched, { walletSendJob: { kind: "claim", scheduleId: "42", job: "j1", txHash: "a09ad2801065b847" } }),
    L.rowState(schedNamesClaimable, { walletPrivateJob: { scheduleId: "42", job: "p1", txHash: "" } }),
    L.rowState(schedNamesClaimable, { walletPrivateJob: { scheduleId: "42", job: "p1", txHash: "b10be3912176c958" } }),
    L.rowState(schedNamesClaimable, { pendingAction: { kind: "claim", scheduleId: "42", tx: "c21cf4023287d069" } }),
    L.rowState(schedNamesClaimable, { claimRequest: { state: "sent" }, confirm: { id: "42" } }),
    L.rowState(schedNamesClaimable, { claimRequest: { state: "pending" }, confirm: { id: "42" } }),
    qml.includes("walletSendJob: root.walletSendJob,"),
    qml.includes("walletPrivateJob: root.walletPrivateJob,"),
  ], [
    "11 Names to claim",
    "preparing the claim",
    "preparing the claim",
    "claim sent, waiting for the network",
    "50 Names to claim",
    "preparing the claim",
    "claim sent, waiting for the network",
    "claim sent, waiting for the network",
    "claim sent, waiting for the network",
    "11 Names to claim",
    true,
    true,
  ]);

  // Item 8: Static audit of Main.qml and logic.mjs.
  // (a) Every `Logic.<name>` in Main.qml exists as an export of logic.mjs.
  const logicRefs = [...new Set([...qml.matchAll(/\bLogic\.([A-Za-z_$][A-Za-z0-9_$]*)/g)].map((m) => m[1]))];
  const missingLogicExports = logicRefs.filter((name) => !(name in L));

  // (b) Every `root.<name>` in Main.qml is a declared root property, function, signal, or Item built-in.
  const qtItemBuiltins = new Set([
    "width", "height", "visible", "enabled", "opacity", "x", "y", "z", "scale", "rotation",
    "objectName", "parent", "anchors", "children", "implicitWidth", "implicitHeight",
    "focus", "activeFocus", "clip", "smooth", "antialiasing", "state", "states", "transitions",
  ]);
  const rootDecls = new Set(qtItemBuiltins);
  const qmlLines = qml.split(/\r?\n/);
  const rootHandlers = [];
  for (let i = 0; i < qmlLines.length; i++) {
    const line = qmlLines[i];
    // Top-level members of root are indented by exactly 4 spaces in Main.qml.
    const propM = line.match(/^    (?:readonly\s+|default\s+|required\s+)?property\s+[A-Za-z0-9_<>.]+\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*:/);
    if (propM) rootDecls.add(propM[1]);
    const fnM = line.match(/^    function\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*\(/);
    if (fnM) rootDecls.add(fnM[1]);
    const sigM = line.match(/^    signal\s+([A-Za-z_$][A-Za-z0-9_$]*)\b/);
    if (sigM) rootDecls.add(sigM[1]);
    const handlerM = line.match(/^    (on[A-Z][A-Za-z0-9_$]*)\s*:/);
    if (handlerM) rootHandlers.push(handlerM[1]);
  }
  const rootRefs = [...new Set([...qml.matchAll(/\broot\.([A-Za-z_$][A-Za-z0-9_$]*)/g)].map((m) => m[1]))];
  const missingRootMembers = rootRefs.filter((name) => !rootDecls.has(name));
  const dupRootHandlers = rootHandlers.filter((h, idx) => rootHandlers.indexOf(h) !== idx);

  // (c) Every module-level `const` in logic.mjs is declared before its first module-level (top-level) use.
  const logicSrc = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");
  const logicLines = logicSrc.split(/\r?\n/);
  const constDecls = [];
  let braceDepth = 0;
  const topLevelLines = [];
  for (let i = 0; i < logicLines.length; i++) {
    const raw = logicLines[i];
    // Strip single-line comments and string literals for brace/identifier scanning.
    const cleanLine = raw
      .replace(/\/\/.*$/, "")
      .replace(/"(?:\\.|[^"\\])*"/g, '""')
      .replace(/'(?:\\.|[^'\\])*'/g, "''");
    if (braceDepth === 0) {
      const cm = cleanLine.match(/^(?:export\s+)?const\s+([A-Za-z_$][A-Za-z0-9_$]*)\b/);
      if (cm) constDecls.push({ name: cm[1], line: i + 1 });
      topLevelLines.push({ line: i + 1, text: cleanLine });
    }
    for (let ch = 0; ch < cleanLine.length; ch++) {
      if (cleanLine[ch] === "{") braceDepth += 1;
      else if (cleanLine[ch] === "}") braceDepth = Math.max(0, braceDepth - 1);
    }
  }
  const tdzConsts = [];
  for (const decl of constDecls) {
    const re = new RegExp("\\b" + decl.name + "\\b");
    for (const tl of topLevelLines) {
      if (tl.line >= decl.line) break;
      if (re.test(tl.text)) {
        tdzConsts.push({ name: decl.name, usedAt: tl.line, declaredAt: decl.line });
        break;
      }
    }
  }
  check("Job M #8: static QML/JS audit (Logic exports, root members, duplicate handlers, top-level const order)", [
    missingLogicExports,
    missingRootMembers,
    dupRootHandlers,
    tdzConsts,
  ], [
    [],
    [],
    [],
    [],
  ]);
}

// ── Job N: live round 7 fixes ───────────────────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const ACCT_A = "11".repeat(32);
  const ACCT_B = "22".repeat(32);
  const ACCT_C = "33".repeat(32);
  const ADDR_1 = "aa".repeat(32);
  const ADDR_2 = "bb".repeat(32);
  const ADDR_3 = "cc".repeat(32);
  const b = (h) => L.base58Of(h);

  const mkRow = (id, addrHex, benHex, claimable, claimed, total) => L.fromModule({
    id,
    address: addrHex,
    address_base58: b(addrHex),
    beneficiary: benHex,
    creator: ACCT_C,
    kind: { type: "linear", start: 0, end: 10 },
    total: String(total),
    claimed: String(claimed),
    claimable: String(claimable),
    locked: String(Math.max(0, total - claimed - claimable)),
    mine: { beneficiary: benHex === ACCT_A },
  });

  // Item 1: Rescan / partial list reply must never drop rows already on screen; only
  // explicit chain removal (`removed`/`hidden`) or `walletChanged: true` removes rows.
  const rows191 = [];
  for (let i = 0; i < 191; i++) {
    const hex = i.toString(16).padStart(64, "0");
    rows191.push(mkRow(i, hex, ACCT_A, 10, 0, 10));
  }
  const partial10 = rows191.slice(0, 10).map((r, i) => Object.assign({}, r, { claimed: i === 0 ? "5" : "0", claimable: i === 0 ? "5" : "10" }));
  const mergedPartial = L.mergeScheduleList(rows191, partial10, { walletChanged: false, removed: [], hidden: [] });
  const mergedWithRemoved = L.mergeScheduleList(rows191.slice(0, 3), [rows191[0]], {
    walletChanged: false,
    removed: [rows191[1].address_base58],
    hidden: [],
  });
  const mergedWalletChanged = L.mergeScheduleList(rows191, partial10, { walletChanged: true });
  check("Job N #1: mergeScheduleList preserves rows across rescans, updates in place, removes only on chain removal or wallet change", [
    mergedPartial.length,
    mergedPartial[0].claimed,
    mergedPartial[190].id,
    mergedWithRemoved.map((r) => String(r.id)),
    mergedWalletChanged.length,
    qml.includes("schedules = Logic.mergeScheduleList(schedules, incomingRows,"),
    qml.includes("walletChanged: switched && !l.partial"),
  ], [
    191,
    "5",
    190,
    ["0", "2"],
    10,
    true,
    true,
  ]);

  // Item 2: Switching wallets immediately shows matching schedules already found on chain.
  const sForA = mkRow(10, ADDR_1, ACCT_A, 50, 0, 50);
  const sForB = mkRow(11, ADDR_2, ACCT_B, 75, 0, 75);
  const sForOther = mkRow(12, ADDR_3, ACCT_C, 20, 0, 20);
  const acctsB = [{ id: ACCT_B, base58: b(ACCT_B), "private": false }];
  const switchedFromScan = L.schedulesForWalletSwitch([sForA, sForB, sForOther], acctsB, []);
  const switchedFromCached = L.schedulesForWalletSwitch([], acctsB, [{
    id: 11,
    address: ADDR_2,
    address_base58: b(ADDR_2),
    beneficiary: ACCT_B,
    creator: ACCT_C,
    kind: { type: "linear", start: 0, end: 10 },
    total: "75",
    claimed: "0",
    claimable: "75",
    locked: "0",
    mine: { beneficiary: true },
  }]);
  check("Job N #2: schedulesForWalletSwitch immediately shows matching schedules for new wallet without stale rows", [
    switchedFromScan.map((r) => String(r.id)),
    switchedFromScan[0].mine.beneficiary,
    switchedFromCached.map((r) => String(r.id)),
    switchedFromCached[0].mine.beneficiary,
    L.schedulesForWalletSwitch([sForA], acctsB, []).length,
    qml.includes("Logic.schedulesForWalletSwitch(allScannedSchedules, accounts, r.cached_schedules)"),
  ], [
    ["11"],
    true,
    ["11"],
    true,
    0,
    true,
  ]);

  // Item 3: Pending send (background worker) does NOT pause chain scan; user reads, pending poll,
  // and one scan chunk take turns cleanly.
  const sendRunning = { kind: "claim", scheduleId: "10", pendingStart: false, job: "j1", txHash: "a09ad280" };
  const sendStarting = { kind: "claim", scheduleId: "10", pendingStart: true, job: "", txHash: "" };
  const privRunning = { scheduleId: "10", job: "p1", txHash: "" };
  check("Job N #3: background pending send does not block chain scan; strict turn-taking priority works", [
    L.isBlockingWalletWrite(true, "wallet", sendRunning, null),
    L.isBlockingWalletWrite(true, "wallet", null, privRunning),
    L.isBlockingWalletWrite(true, "wallet", sendStarting, null),
    L.isBlockingWalletWrite(true, "wallet", null, null),
    L.shouldPauseScan(false, 0, false),
    L.shouldPauseScan(false, 1, false),
    L.shouldPauseScan(false, 0, true),
    L.nextBackgroundTurn({ walletWriting: false, userReadsInFlight: 1, pendingPollInFlight: false, scanBusy: false, pendingPollDue: true, chainOpen: true, scanStarted: true, scanDone: false, scanDeferred: false }),
    L.nextBackgroundTurn({ walletWriting: false, userReadsInFlight: 0, pendingPollInFlight: false, scanBusy: false, pendingPollDue: true, chainOpen: true, scanStarted: true, scanDone: false, scanDeferred: false }),
    L.nextBackgroundTurn({ walletWriting: false, userReadsInFlight: 0, pendingPollInFlight: false, scanBusy: false, pendingPollDue: false, chainOpen: true, scanStarted: true, scanDone: false, scanDeferred: false }),
    L.nextBackgroundTurn({ walletWriting: false, userReadsInFlight: 0, pendingPollInFlight: false, scanBusy: false, pendingPollDue: false, chainOpen: true, scanStarted: true, scanDone: true, scanDeferred: true }),
    L.nextBackgroundTurn({ walletWriting: false, userReadsInFlight: 0, pendingPollInFlight: false, scanBusy: false, pendingPollDue: false, chainOpen: true, scanStarted: true, scanDone: true, scanDeferred: false }),
    L.nextBackgroundTurn({ walletWriting: false, userReadsInFlight: 0, pendingPollInFlight: true, scanBusy: false, pendingPollDue: true, chainOpen: true, scanStarted: true, scanDone: false, scanDeferred: false }),
    L.nextBackgroundTurn({ walletWriting: false, userReadsInFlight: 0, pendingPollInFlight: false, scanBusy: true, pendingPollDue: true, chainOpen: true, scanStarted: true, scanDone: false, scanDeferred: false }),
    L.scanTimerAction({ chainOpen: true, scanBusy: false, walletWriting: false, userReadsInFlight: 0, pendingPollActive: false }),
    L.scanTimerAction({ chainOpen: true, scanBusy: false, walletWriting: false, userReadsInFlight: 0, pendingPollActive: true }),
    L.scanResumeAction({ chainOpen: true, scanStarted: true, scanBusy: false, walletWriting: false, userReadsInFlight: 0, pendingPollActive: false, scanDone: true, scanDeferred: true }),
    L.scanResumeAction({ chainOpen: true, scanStarted: true, scanBusy: false, walletWriting: false, userReadsInFlight: 0, pendingPollActive: true, scanDone: false, scanDeferred: true }),
    qml.includes("readonly property bool walletWriting: Logic.isBlockingWalletWrite(busy, activeSigner, walletSendJob, walletPrivateJob)"),
    qml.includes("function runNextBackgroundTurn()"),
    qml.includes("function requestPendingPoll(kind)"),
  ], [
    false,
    false,
    true,
    true,
    false,
    true,
    true,
    "wait",
    "poll",
    "scan",
    "scan",
    "idle",
    "wait",
    "wait",
    { run: true, defer: false },
    { run: false, defer: true },
    "next",
    "none",
    true,
    true,
    true,
  ]);

  // Item 5: Pending claim row matches sheet state ("preparing the claim" until txHash, then "claim sent, waiting for the network").
  check("Job N #5: pendingClaimRowPhase distinguishes preparing vs sent for public and private claims", [
    L.pendingClaimRowPhase(sForA, { walletSendJob: { kind: "claim", scheduleId: "10", pendingStart: true } }),
    L.pendingClaimRowPhase(sForA, { walletSendJob: { kind: "claim", scheduleId: "10", job: "j1", phase: "preparing", txHash: "" } }),
    L.pendingClaimRowPhase(sForA, { walletSendJob: { kind: "claim", scheduleId: "10", job: "j1", phase: "waiting", txHash: "deadbeef1234" } }),
    L.pendingClaimRowPhase(sForA, { walletPrivateJob: { scheduleId: "10", job: "p1", phase: "proving", txHash: "" } }),
    L.pendingClaimRowPhase(sForA, { walletPrivateJob: { scheduleId: "10", job: "p1", phase: "waiting", txHash: "feedface5678" } }),
    L.pendingClaimRowPhase(sForB, { walletSendJob: { kind: "claim", scheduleId: "10", job: "j1", txHash: "deadbeef1234" } }),
    L.pendingClaimRowPhase(sForA, { claimRequest: { state: "running", phase: "prove" }, confirm: { id: "10" } }),
    L.pendingClaimRowPhase(sForA, { claimRequest: { state: "running", phase: "confirm" }, confirm: { id: "10" } }),
    L.pendingClaimRowPhase(sForA, { claimRequest: { state: "sent" }, confirm: { id: "10" } }),
  ], [
    "preparing",
    "preparing",
    "sent",
    "preparing",
    "sent",
    "",
    "preparing",
    "sent",
    "sent",
  ]);

  // Item 6: After a claim lands, keep selection on the claimed schedule (shown as finished) with
  // no other schedule's Check claim button beside it, until the user picks another schedule.
  const claimedFinished = mkRow(10, ADDR_1, ACCT_A, 0, 50, 50);
  const otherClaimable = mkRow(20, ADDR_2, ACCT_A, 30, 0, 30);
  const stillSelected = L.resolveSelectedSchedule([otherClaimable], [claimedFinished, otherClaimable], 10, "claim", "10");
  const afterPickingOther = L.resolveSelectedSchedule([otherClaimable], [claimedFinished, otherClaimable], 20, "claim", "10");
  const afterClosingResult = L.resolveSelectedSchedule([otherClaimable], [claimedFinished, otherClaimable], 10, "", "");
  check("Job N #6: resolveSelectedSchedule keeps claimed finished schedule selected with no Check claim button until user moves on", [
    stillSelected ? String(stillSelected.id) : "",
    stillSelected ? L.isClosed(stillSelected) : false,
    stillSelected ? L.above(stillSelected.claimable, "0") : true,
    afterPickingOther ? String(afterPickingOther.id) : "",
    afterClosingResult ? String(afterClosingResult.id) : "",
    qml.includes("readonly property var selected: Logic.resolveSelectedSchedule(shownSchedules, recipientSchedules, recipientId, resultAt, resultFor, hasSigner)"),
  ], [
    "10",
    true,
    false,
    "20",
    "20",
    true,
  ]);

  // Item 7: After "Stop using this folder", immediately return to read-only list of all schedules
  // with no leftover wallet filter and without resetting the same-network scan.
  const roFromAll = L.readOnlySchedulesFromCache([sForA, sForB, sForOther], []);
  const closeBlock = qml.slice(qml.indexOf("function closeWalletFolder()"), qml.indexOf("function chooseConnectNames()"));
  check("Job N #7: Stop using this folder returns immediately to full read-only list with no wallet filter", [
    roFromAll.length,
    roFromAll.every((r) => r.read_only === true && r.mine_labeled === false && !r.mine.beneficiary && !r.mine.creator),
    closeBlock.includes("Logic.readOnlySchedulesFromCache(allScannedSchedules, r.cached_schedules)"),
    closeBlock.includes("readChain(true)"),
    closeBlock.includes("resetScan()"),
  ], [
    3,
    true,
    true,
    true,
    false,
  ]);
}

// ── Job O: Live round 8 fixes (Vest 0.11.0) ───────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const txHash = "deadbeef0123456789deadbeef0123456789deadbeef0123456789deadbeef01";
  const shortTx = L.short(txHash);
  const sched = {
    id: 10,
    total: "100",
    claimed: "0",
    claimable: "100",
    claimable_display: "100 Names",
    token: "22".repeat(32),
  };

  // Item 1: Un-done block finality text & transitions (included -> gone -> included again).
  const lineWaiting = L.walletSendingLine(1_000, 16_000, "", "", txHash, 0, 0, 6);
  const lineIncluded = L.walletSendingLine(1_000, 31_000, "", "", txHash, 16812, 2, 6);
  const lineBackToWaiting = L.walletSendingLine(1_000, 91_000, "", "", txHash, 0, 0, 6);
  const lineReIncluded = L.walletSendingLine(1_000, 121_000, "", "", txHash, 16827, 5, 6);
  const jobIncluded = { kind: "claim", scheduleId: "10", job: "ws-1", txHash, includedBlock: 16812, confirmations: 2, finalityDepth: 6 };
  const jobReorged = { kind: "claim", scheduleId: "10", job: "ws-1", txHash, includedBlock: 0, confirmations: 0, finalityDepth: 6, reorgedFrom: 16812 };
  const pollInc = L.walletSendPollAction({ ok: true, state: "running", tx_hash: txHash, included_block: 16812, confirmations: 2, finality_depth: 6 }, 0, true);
  const pollReorg = L.walletSendPollAction({ ok: true, state: "running", tx_hash: txHash, included_block: null, confirmations: null, finality_depth: 6, reorged_from: 16812, refresh_needed: true }, 0, true);

  check("Job O #1: un-done block shows included (not final yet), then returns to Sent · waiting for the network without failing", [
    lineWaiting.includes("Sent · transaction " + shortTx + " · waiting for the network"),
    lineIncluded.includes("Included in block 16,812 (not final yet · 2 of 6 blocks)"),
    lineIncluded.includes("transaction " + shortTx),
    lineBackToWaiting.includes("Sent · transaction " + shortTx + " · waiting for the network"),
    !lineBackToWaiting.toLowerCase().includes("failed"),
    lineReIncluded.includes("Included in block 16,827 (not final yet · 5 of 6 blocks)"),
    L.pendingClaimRowPhase(sched, { walletSendJob: jobIncluded }),
    L.rowState(sched, { walletSendJob: jobIncluded }),
    L.pendingClaimRowPhase(sched, { walletSendJob: jobReorged }),
    L.rowState(sched, { walletSendJob: jobReorged }),
    L.schedulePendingSendNote(sched, jobIncluded, null).includes("included in block 16,812 (not final yet)"),
    L.schedulePendingSendNote(sched, jobReorged, null).includes("sent · transaction " + shortTx + " · waiting for the network"),
    pollInc.action,
    pollInc.includedBlock,
    pollInc.confirmations,
    pollReorg.action,
    pollReorg.includedBlock,
    pollReorg.reorgedFrom,
    pollReorg.refreshNeeded,
    qml.includes("if (next.refreshNeeded || (prevBlk > 0 && nextBlk === 0))"),
  ], [
    true,
    true,
    true,
    true,
    true,
    true,
    "included",
    "Included in block 16,812 (not final yet · 2 of 6 blocks)",
    "sent",
    "claim sent, waiting for the network",
    true,
    true,
    "running",
    16812,
    2,
    "running",
    0,
    16812,
    true,
    true,
  ]);

  // Item 2: Set-up sheet omits "About" when fee is exact (fee_simulated: true), keeps "About" when approximate.
  const DEF_N = "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk";
  const ATA_N = "6uZKYX11111111111111111111111111111111111111";
  const PAYER_N = "EeQRYT111111111111111111111111111111111173AM";
  const exactSetupOffer = L.ataSetupSheetOffer({
    name: "Names",
    definition: DEF_N,
    account: ATA_N,
    setup_fee_display: "471,224 LEZ",
    setup_reserve_display: "587,672 LEZ",
    fee_payer: PAYER_N,
    fee_payer_balance_display: "10,000,000 LEZ",
    fee_simulated: true,
    covered: true,
  });
  const approxSetupOffer = L.ataSetupSheetOffer({
    name: "Names",
    definition: DEF_N,
    account: ATA_N,
    setup_fee_display: "471,224 LEZ",
    setup_reserve_display: "587,672 LEZ",
    fee_payer: PAYER_N,
    fee_simulated: false,
    covered: true,
  });
  const exactAddView = L.addTokenPlanView({
    signer: "wallet",
    definition: DEF_N,
    name: "Names",
    ready: false,
    account: ATA_N,
    fee_payer: PAYER_N,
    fee_payer_balance_display: "10,000,000 LEZ",
    setup_fee_display: "471,224 LEZ",
    setup_reserve_display: "587,672 LEZ",
    fee_simulated: true,
    covered: true,
  }, 0);
  const approxAddView = L.addTokenPlanView({
    signer: "names",
    definition: DEF_N,
    name: "Names",
    ready: false,
    account: ATA_N,
    fee_payer: PAYER_N,
    setup_fee_display: "471,224 LEZ",
    setup_reserve_display: "587,672 LEZ",
    fee_simulated: false,
    covered: true,
  }, 0);
  check("Job O #2: set-up fee quote is exact when simulated and keeps 'About' when estimated", [
    exactSetupOffer.feeLine.startsWith("471,224 LEZ now (at most 587,672 LEZ if the network fee rises before it is included)"),
    exactSetupOffer.feeLine.toLowerCase().includes("about"),
    approxSetupOffer.feeLine.startsWith("About 471,224 LEZ (reserves 587,672 LEZ)"),
    exactAddView.feeLine.startsWith("Network fee: 471,224 LEZ now (at most 587,672 LEZ if the network fee rises before it is included)"),
    exactAddView.feeLine.toLowerCase().includes("about"),
    approxAddView.feeLine.includes("about 471,224 LEZ"),
    qml.includes('JSON.stringify({ definition: tokB58, owner: ownerB58, simulate: true })'),
    qml.includes('JSON.stringify({ definition: t, simulate: true })'),
  ], [true, false, true, true, false, true, true, true]);

  // Item 3: "New: N schedules from …" clears on every signer change, never shows in read-only, and counts only schedules involving the open wallet.
  const WALLET_A = "11".repeat(32);
  const WALLET_B = "22".repeat(32);
  const CREATOR_X = "33".repeat(32);
  const SCHED_A = L.fromModule({
    id: 1, address: "aa".repeat(32), address_base58: L.base58Of("aa".repeat(32)),
    creator: CREATOR_X, beneficiary: WALLET_A,
    total: "100", claimed: "0", claimable: "100", locked: "0",
    kind: { type: "linear", start: 0, end: 10 },
    mine: { beneficiary: true, creator: false, cancel_authority: false, milestone_authority: false },
  });
  const SCHED_B = L.fromModule({
    id: 2, address: "bb".repeat(32), address_base58: L.base58Of("bb".repeat(32)),
    creator: CREATOR_X, beneficiary: WALLET_B,
    total: "100", claimed: "0", claimable: "100", locked: "0",
    kind: { type: "linear", start: 0, end: 10 },
    mine: { beneficiary: false, creator: false, cancel_authority: false, milestone_authority: false },
  });
  const foundMixed = [
    { id: 1, address: "aa".repeat(32), address_base58: L.base58Of("aa".repeat(32)), creator: CREATOR_X, beneficiary: WALLET_A },
    { id: 1, address: "aa".repeat(32), address_base58: L.base58Of("aa".repeat(32)), creator: CREATOR_X, beneficiary: WALLET_A },
    { id: 2, address: "bb".repeat(32), address_base58: L.base58Of("bb".repeat(32)), creator: CREATOR_X, beneficiary: WALLET_B },
  ];
  const acctsA = [{ id: WALLET_A, base58: L.base58Of(WALLET_A), private: false }];
  const acctsB = [{ id: WALLET_B, base58: L.base58Of(WALLET_B), private: false }];
  const openBlock = qml.slice(qml.indexOf("function openWalletFolder("), qml.indexOf("function closeWalletFolder("));
  const closeBlock3 = qml.slice(qml.indexOf("function closeWalletFolder("), qml.indexOf("function chooseConnectNames("));
  const chooseNamesBlock = qml.slice(qml.indexOf("function chooseConnectNames("), qml.indexOf("function refresh("));
  const namesReadBlock = qml.slice(qml.indexOf("function namesAccountsRead("), qml.indexOf("function retryBalances("));
  check("Job O #3: New banner clears on every signer change, hides in read-only, and counts only open wallet's schedules", [
    L.pruneNewFound(foundMixed, [SCHED_A, SCHED_B], false, []).length,
    L.pruneNewFound(foundMixed, [SCHED_A, SCHED_B], true, acctsA).map((x) => x.id),
    L.pruneNewFound(foundMixed, [SCHED_A, SCHED_B], true, acctsB).map((x) => x.id),
    L.pruneNewFound(foundMixed, [], true, acctsA).map((x) => x.id),
    L.newLine(L.pruneNewFound(foundMixed, [SCHED_A, SCHED_B], true, acctsA), { [CREATOR_X]: "alice" }),
    qml.includes("onActiveSignerChanged:") && qml.slice(qml.indexOf("onActiveSignerChanged:"), qml.indexOf("readonly property bool hasSigner")).includes("newFound = []"),
    openBlock.includes("newFound = []"),
    closeBlock3.includes("newFound = []"),
    chooseNamesBlock.includes("newFound = []"),
    namesReadBlock.includes("newFound = []"),
    qml.includes('if (cGen === connGen && hasSigner && r["new"] && r["new"].length)'),
  ], [
    0,
    [1],
    [2],
    [1],
    "New: 1 schedule from alice",
    true,
    true,
    true,
    true,
    true,
    true,
  ]);

  // Item 4: Destination line during claim check after set-up shows fixed account or "Checking…", NEVER the owner address.
  const OWNER_O4 = "44".repeat(32);
  const ATA_O4 = "55".repeat(32);
  const TOK_O4 = "66".repeat(32);
  const schedO4 = L.fromModule({
    id: 50,
    beneficiary: OWNER_O4,
    token: TOK_O4,
    token_base58: L.base58Of(TOK_O4),
    token_name: "Names",
    total: "100",
    claimed: "0",
    claimable: "100",
    locked: "0",
    kind: { type: "linear", start: 0, end: 10 },
    mine: { beneficiary: true },
  });
  const ownerShortO4 = L.short(L.base58Of(OWNER_O4));
  const ataB58O4 = L.base58Of(ATA_O4);
  const ataShortO4 = L.short(ataB58O4);
  check("Job O #4: ownDestinationDetail shows fixed account or 'Checking…' while loading after set-up, never the owner address", [
    L.ownDestinationDetail(schedO4, [], false, false, {}, [], "wallet", true, null, ""),
    L.ownDestinationDetail(schedO4, [], false, false, {}, [], "wallet", true, null, ataB58O4),
    L.ownDestinationDetail(schedO4, [], false, false, {}, [], "wallet", true, null, L.base58Of(OWNER_O4)),
    L.ownDestinationDetail(schedO4, [], false, false, {}, [], "wallet", true, null, "").includes(ownerShortO4),
    L.ownDestinationDetail(schedO4, [], false, false, {}, [], "wallet", true, null, ataB58O4).includes(ownerShortO4),
    L.ownDestinationDetail(L.fromModule({ id: 51, beneficiary: OWNER_O4, token: "LEZ" }), [], false, false, {}, [], "wallet", true, null, ""),
    qml.includes("readonly property string selectedDestAccountHint:"),
  ], [
    "Checking…",
    ataShortO4,
    "Checking…",
    false,
    false,
    ownerShortO4,
    true,
  ]);
}

// ── Job P: Names Wallet round-9 fixes ──────────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");

  // Item 2: Names mode claim sheet "Receives" line shows the real destination (fixed account or
  // ordinary account that holds the token), never the owner when the call pays another account.
  const OWNER_P2 = "71".repeat(32);
  const ATA_P2 = "72".repeat(32);
  const ORD_P2 = "73".repeat(32);
  const ownerB58 = L.base58Of(OWNER_P2);
  const ataB58 = L.base58Of(ATA_P2);
  const ordB58 = L.base58Of(ORD_P2);
  const ataReply = {
    ok: true,
    is_token: true,
    token_name: "Names",
    caller_hex: OWNER_P2,
    to: "Public/" + ataB58,
    to_hex: ATA_P2,
    ata_account: ataB58,
    ata_account_hex: ATA_P2,
  };
  const ordReply = {
    ok: true,
    is_token: true,
    token_name: "Names",
    caller_hex: OWNER_P2,
    to: "Public/" + ordB58,
    to_hex: ORD_P2,
  };
  const resolvedAta = L.namesClaimDestination(ataReply, "", OWNER_P2, null);
  const resolvedOrd = L.namesClaimDestination(ordReply, "", OWNER_P2, null);
  const ataConfirm = {
    isPrivate: false,
    isToken: true,
    isAta: resolvedAta.isAta,
    tokenName: "Names",
    destAccount: resolvedAta.destAccount,
    feePayer: OWNER_P2,
    to: "",
  };
  const ordConfirm = {
    isPrivate: false,
    isToken: true,
    isAta: resolvedOrd.isAta,
    tokenName: "Names",
    destAccount: resolvedOrd.destAccount,
    feePayer: OWNER_P2,
    to: "",
  };
  const beginClaimBlock = qml.slice(qml.indexOf("function beginClaim()"), qml.indexOf("function beginPrivateClaim("));
  check("Job P #2: Names mode claim sheet Receives shows the real destination (fixed account or ordinary holding), never the owner", [
    resolvedAta.destAccount,
    resolvedAta.isAta,
    L.claimSheetReceivesValue(ataConfirm, {}),
    L.claimSheetReceivesValue(ataConfirm, {}).includes(L.short(ownerB58)),
    resolvedOrd.destAccount,
    resolvedOrd.isAta,
    L.claimSheetReceivesValue(ordConfirm, {}),
    L.claimSheetReceivesValue(ordConfirm, {}).includes(L.short(ownerB58)),
    L.claimResultToLabel(ataConfirm, {}),
    beginClaimBlock.includes("Logic.namesClaimDestination(r, to, s.beneficiary, receiverToken)"),
    beginClaimBlock.includes('to = "Public/" + receiverToken.destAccount'),
  ], [
    ATA_P2,
    true,
    L.short(ataB58) + " (public)",
    false,
    ORD_P2,
    false,
    L.short(ordB58) + ": the account in this wallet that already holds Names",
    false,
    L.short(ataB58),
    true,
    false,
  ]);

  // Item 3: Cold-start list reply is never dropped before async settings() sets chainOpen,
  // and a completed disk scan (known > 0, changed: false) triggers a list reload if the view
  // has not loaded yet (without looping once listLoadedOnce is true).
  const readChainBlock = qml.slice(qml.indexOf("function readChain()"), qml.indexOf("Timer { id: listRetryTimer"));
  const stillCurrentIdx = readChainBlock.indexOf("var stillCurrent = Logic.listAnswerCurrent");
  const loadingFalseIdx = readChainBlock.indexOf("loading = false");
  const readNamesBlock = qml.slice(qml.indexOf("function readNames()"), qml.indexOf("property bool namesCheckPending"));
  const discoverBlock = qml.slice(qml.indexOf("function discoverOnce()"), qml.indexOf("Timer {\n        id: scanTimer"));
  const completeDiskScan = { ok: true, done: true, known: 259, incoming: 0, changed: false, found: [] };
  const completeDiskScanWallet = { ok: true, done: true, known: 263, incoming: 12, changed: false, found: [] };
  check("Job P #3: cold-start list reply accepted before settings() opens chainOpen; complete disk scan reloads empty unloaded view without looping", [
    // Cold start with no signer (canReadChain=false, wasLoading=true): accepted!
    L.listAnswerCurrent(0, 0, false, true, { ok: true, schedules: [{}] }),
    // Cold start where loading was already cleared by an earlier read, reply ok=true, same connGen: accepted!
    L.listAnswerCurrent(0, 0, false, false, { ok: true, schedules: [{}] }),
    // Stale reply from before a disconnect / wallet switch (connGen bumped): dropped!
    L.listAnswerCurrent(0, 1, true, true, { ok: true, schedules: [{}] }),
    // Failed reply while disconnected and not loading: dropped.
    L.listAnswerCurrent(0, 0, false, false, { ok: false, error: "offline" }),
    // Main.qml captures stillCurrent BEFORE setting loading = false.
    stillCurrentIdx >= 0 && loadingFalseIdx > stillCurrentIdx,
    // Complete disk scan (259 known, changed: false) with 0 rows and listLoadedOnce=false -> reloads!
    L.scanNeedsListReload(completeDiskScan, 0, false, false),
    L.scanNeedsListReload(completeDiskScanWallet, 0, true, false),
    // Once listLoadedOnce=true (even if wallet legitimately has 0 matching rows) -> does NOT loop!
    L.scanNeedsListReload(completeDiskScan, 0, true, true),
    L.scanNeedsListReload(completeDiskScan, 259, false, true),
    // Actual scan changes always trigger reload even when listLoadedOnce=true.
    L.scanNeedsListReload({ ok: true, done: true, known: 260, changed: true, found: ["abc"] }, 259, false, true),
    // Main.qml wiring for readNames and discoverOnce.
    readNamesBlock.includes("if (earlyChainRead && chainOpen && listLoadedOnce)"),
    discoverBlock.includes("Logic.scanNeedsListReload(r, schedules.length, hasSigner, listLoadedOnce)"),
  ], [
    true,
    true,
    false,
    false,
    true,
    true,
    true,
    false,
    false,
    true,
    true,
    true,
  ]);

  // Item 4: Once a private claim is sent (txHash present), the button must not say "Proving…"
  // (it hides the button and shows Close, and walletPrivateClaimBusyLabel returns "Sent").
  const privConf = { id: "7", walletSigner: true, isPrivate: true, needsHolding: false, fee: { ok: true } };
  const privJobProving = { job: "pc-1", scheduleId: "7", txHash: "" };
  const privJobSent = { job: "pc-1", scheduleId: "7", txHash: "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2" };
  const stateProving = L.ataSetupSheetActionState(privConf, null, privJobProving);
  const stateSent = L.ataSetupSheetActionState(privConf, null, privJobSent);
  check("Job P #4: private claim button stops saying Proving… once sent (hides button, shows Close, busyLabel is Sent)", [
    L.walletPrivateClaimBusyLabel(null),
    L.walletPrivateClaimBusyLabel(privJobProving),
    L.walletPrivateClaimBusyLabel(privJobSent),
    L.privateBusyLabel({ state: "running", tx: privJobSent.txHash }),
    stateProving.showConfirmClaimButton,
    stateProving.showCloseButton,
    stateSent.showConfirmClaimButton,
    stateSent.showCloseButton,
    stateSent.privateSent,
    qml.includes("Logic.ataSetupSheetActionState(root.confirm, root.walletSendJob, root.walletPrivateJob, root.claimRequest)"),
    qml.includes("Logic.walletPrivateClaimBusyLabel(root.walletPrivateJob)"),
  ], [
    "Starting…",
    "Proving…",
    "Sent",
    "Sent",
    true,
    false,
    false,
    true,
    true,
    true,
    true,
  ]);

  // Item 5: Names Wallet sends use the same sent-waiting wording and the same 6-block finality
  // wait ("Included in block N (not final yet)", back to waiting if the block is un-done).
  const TX_NAMES = "c6d0f1abcdef0123456789abcdef0123456789abcdef0123456789abcdef3e3a";
  const paStart = { kind: "claim", scheduleId: "42", at: "claim", tx: TX_NAMES, includedBlock: 0, confirmations: 0, finalityDepth: 6 };
  const outPend0 = L.namesPendingTxOutcome(paStart, { ok: true, state: "pending", included_block: null, confirmations: 0, finality_depth: 6, final: false });
  const outInc1 = L.namesPendingTxOutcome(paStart, { ok: true, state: "included", included_block: 16812, confirmations: 0, finality_depth: 6, final: false });
  const paInc1 = Object.assign({}, paStart, { includedBlock: outInc1.block, confirmations: outInc1.confirmations });
  const outReorg = L.namesPendingTxOutcome(paInc1, { ok: true, state: "pending", included_block: null, confirmations: 0, finality_depth: 6, final: false });
  const paReorg = Object.assign({}, paInc1, { includedBlock: 0, confirmations: 0 });
  const outInc2 = L.namesPendingTxOutcome(paReorg, { ok: true, state: "included", included_block: 16827, confirmations: 5, finality_depth: 6, final: false });
  const paInc2 = Object.assign({}, paReorg, { includedBlock: outInc2.block, confirmations: outInc2.confirmations });
  const outFinal = L.namesPendingTxOutcome(paInc2, { ok: true, state: "final", included_block: 16827, confirmations: 6, finality_depth: 6, final: true });
  const outRev = L.namesPendingTxOutcome(paInc2, { ok: true, state: "reverted", included_block: 16827, confirmations: 6, finality_depth: 6, final: true, reverted: true });
  const sched42 = { id: 42, token: "00".repeat(32), claimable: "100", claimable_display: "100 LEZ", claimed: "0", total: "1000" };
  const pollBlock = qml.slice(qml.indexOf("function pollPendingAction()"), qml.indexOf("Timer { id: pendingPollTimer"));
  check("Job P #5: Names Wallet sends match wallet-folder sent wording and wait 6 blocks for finality (with reorg recovery)", [
    L.sentWaitingLine({ tx: TX_NAMES }),
    L.namesPendingStatusLine(paStart),
    L.namesPendingStatusLine(paInc1),
    L.namesPendingStatusLine(paReorg),
    L.namesPendingStatusLine(paInc2),
    outPend0.action,
    outPend0.reorged,
    outInc1.action,
    outInc1.block,
    outReorg.action,
    outReorg.reorged,
    outInc2.action,
    outInc2.confirmations,
    outFinal.action,
    outRev.action,
    L.rowState(sched42, { pendingAction: paStart }),
    L.rowState(sched42, { pendingAction: paInc1 }),
    L.rowState(sched42, { pendingAction: paReorg }),
    pollBlock.includes('call("wallet_send_status", ["tx:" + txHash]'),
    pollBlock.includes("Logic.applyPendingTxPoll("),
    qml.includes("Logic.namesPendingStatusLine("),
    qml.includes("if (pendingAction !== null && pendingAction.snapshot && !pendingAction.tx)"),
  ], [
    "Sent · transaction c6d0f1…3e3a · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.",
    "Sent · transaction c6d0f1…3e3a · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.",
    "Included in block 16,812 (not final yet · 0 of 6 blocks) · transaction c6d0f1…3e3a.",
    "Sent · transaction c6d0f1…3e3a · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.",
    "Included in block 16,827 (not final yet · 5 of 6 blocks) · transaction c6d0f1…3e3a.",
    "pending",
    false,
    "included",
    16812,
    "pending",
    true,
    "included",
    5,
    "final",
    "reverted",
    "claim sent, waiting for the network",
    "Included in block 16,812 (not final yet · 0 of 6 blocks)",
    "claim sent, waiting for the network",
    true,
    true,
    true,
    true,
  ]);

  // Item 6: Names-mode set-up fee always keeps "About"/"about" (never presented as exact;
  // Names Wallet shows the exact figure before approval).
  const namesSetupOffer = L.ataSetupSheetOffer({
    signer: "names",
    tokenName: "Names",
    tokenBase58: "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk",
    ataAccount: ataB58,
    feeDisplay: "471,224 LEZ",
    reserveDisplay: "587,672 LEZ",
    fee_simulated: true, // even if true were passed accidentally, Names mode still keeps "About"
    feePayer: ownerB58,
    covered: true,
  });
  const namesAddView = L.addTokenPlanView({
    signer: "names",
    definition: "F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk",
    name: "Names",
    symbol: "Names",
    ready: false,
    is_ata: true,
    account: ataB58,
    fee_payer: ownerB58,
    setup_fee_display: "471,224 LEZ",
    setup_reserve_display: "587,672 LEZ",
    fee_simulated: true,
    covered: true,
  }, 0);
  check("Job P #6: Names-mode set-up fee always shows About/about and never presents the estimate as exact", [
    namesSetupOffer.feeLine.startsWith("About 471,224 LEZ"),
    namesAddView.feeLine.includes("about 471,224 LEZ"),
    namesAddView.feeLine.includes("confirmed in Names Wallet"),
    beginClaimBlock.includes('signer: "names"'),
    beginClaimBlock.includes("fee_simulated: false"),
    beginClaimBlock.includes("Names Wallet confirms the exact network fee before you approve."),
  ], [true, true, true, true, true, true]);
}

// ── Job Q: live round 10 fixes (Vest 0.11.0) ───────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const ACCT_ME = "11".repeat(32);
  const ACCT_OTHER = "22".repeat(32);
  const CREATOR = "33".repeat(32);
  const ADDR_KNOWN = "a1".repeat(32);
  const ADDR_NEW = "a2".repeat(32);
  const myAccts = [{ id: ACCT_ME, base58: L.base58Of(ACCT_ME), private: false }];

  const mkSched = (id, addrHex, benHex, claimable, claimed, total, extra) => Object.assign(L.fromModule({
    id,
    address: addrHex,
    address_base58: L.base58Of(addrHex),
    creator: CREATOR,
    beneficiary: benHex,
    total: String(total),
    claimed: String(claimed),
    claimable: String(claimable),
    locked: String(Math.max(0, total - claimed - claimable)),
    kind: { type: "linear", start: 0, end: 10 },
    mine: { beneficiary: benHex === ACCT_ME, creator: false, cancel_authority: false, milestone_authority: false },
  }), extra || {});

  // Item 1: No false "New:" banners on signer open / switch / restart; real new schedule after load shows 1.
  const knownRow = mkSched(1, ADDR_KNOWN, ACCT_ME, 100, 0, 100);
  const incomingKnown = [{ id: 1, address: ADDR_KNOWN, address_base58: L.base58Of(ADDR_KNOWN), creator: CREATOR, beneficiary: ACCT_ME }];
  const incomingFresh = [{ id: 2, address: ADDR_NEW, address_base58: L.base58Of(ADDR_NEW), creator: CREATOR, beneficiary: ACCT_ME }];
  const namesReadBlockQ = qml.slice(qml.indexOf("function namesAccountsRead("), qml.indexOf("function retryBalances("));
  const discoverBlockQ = qml.slice(qml.indexOf("function discoverOnce()"), qml.indexOf("Timer {\n        id: scanTimer"));
  const applyClaimBlockQ = qml.slice(qml.indexOf("function applyImmediateClaimUpdate("), qml.indexOf("function startWalletSend("));
  check("Job Q #1: mergeNewFound suppresses false New banners on open/restart and announces a schedule created after load", [
    // Opening signer before initial list loads -> no banner.
    L.mergeNewFound([], incomingFresh, [], { hasSigner: true, cGen: 2, connGen: 2, listLoadedOnce: false, activeSignerAccounts: myAccts }).length,
    // Stale discover from earlier connection generation -> no banner.
    L.mergeNewFound([], incomingFresh, [knownRow], { hasSigner: true, cGen: 1, connGen: 2, listLoadedOnce: true, activeSignerAccounts: myAccts }).length,
    // Read-only mode -> no banner.
    L.mergeNewFound([], incomingFresh, [knownRow], { hasSigner: false, cGen: 2, connGen: 2, listLoadedOnce: true, activeSignerAccounts: [] }).length,
    // Schedule already present in loaded list (e.g. restart with complete scan on disk) -> no banner.
    L.mergeNewFound([], incomingKnown, [knownRow], { hasSigner: true, cGen: 2, connGen: 2, listLoadedOnce: true, activeSignerAccounts: myAccts }).length,
    // Brand-new schedule created after load -> banner with 1!
    L.newLine(
      L.mergeNewFound([], incomingFresh, [knownRow], { hasSigner: true, cGen: 2, connGen: 2, listLoadedOnce: true, activeSignerAccounts: myAccts }),
      { [CREATOR]: "alice" }
    ),
    namesReadBlockQ.includes("connGen += 1"),
    discoverBlockQ.includes("Logic.mergeNewFound("),
    applyClaimBlockQ.includes("Logic.pruneNewFound(newFound, schedules, hasSigner, activeSignerAccounts)"),
  ], [
    0,
    0,
    0,
    0,
    "New: 1 schedule from alice",
    true,
    true,
    true,
  ]);

  // Item 2: "Fully claimed." must NOT appear while a claim is waiting for 6-block finality
  // (tested for BOTH wallet-folder sends and Names Wallet sends, including block inclusion & reorg).
  const includedOnChain = mkSched(42, ADDR_KNOWN, ACCT_ME, 0, 100, 100);
  const TX_Q2 = "d00d0123456789abcdef0123456789abcdef0123456789abcdef0123456789ab";
  const pendWalletInc = { walletSendJob: { kind: "claim", scheduleId: "42", job: "ws-1", txHash: TX_Q2, includedBlock: 17053, confirmations: 1, finalityDepth: 6 } };
  const pendWalletReorg = { walletSendJob: { kind: "claim", scheduleId: "42", job: "ws-1", txHash: TX_Q2, includedBlock: 0, confirmations: 0, finalityDepth: 6, reorgedFrom: 17053 } };
  const pendPrivateInc = { walletPrivateJob: { scheduleId: "42", job: "pc-1", txHash: TX_Q2, includedBlock: 17053, confirmations: 2, finalityDepth: 6 } };
  const pendNamesInc = { pendingAction: { kind: "claim", scheduleId: "42", tx: TX_Q2, includedBlock: 17053, confirmations: 0, finalityDepth: 6 } };
  const pendNamesReorg = { pendingAction: { kind: "claim", scheduleId: "42", tx: TX_Q2, includedBlock: 0, confirmations: 0, finalityDepth: 6 } };
  const pendNone = { walletSendJob: null, walletPrivateJob: null, pendingAction: null, claimRequest: null, confirm: null };

  check("Job Q #2: schedule stays Claimable and never shows 'Fully claimed.' until 6-block finality (wallet-folder & Names Wallet)", [
    // Wallet-folder public claim included in block 17053 (1 of 6):
    L.receiveCategory(includedOnChain, pendWalletInc),
    L.visibleSchedules([includedOnChain], "claimable", true, true, pendWalletInc).length,
    L.visibleSchedules([includedOnChain], "closed", true, true, pendWalletInc).length,
    L.rowState(includedOnChain, pendWalletInc),
    L.statusLine(includedOnChain, pendWalletInc),
    L.showSeeInFinishedLink("claim", "42", false, true, "claimable", [includedOnChain], true, true, pendWalletInc),
    // Wallet-folder public claim reorged back to waiting:
    L.receiveCategory(includedOnChain, pendWalletReorg),
    L.statusLine(includedOnChain, pendWalletReorg),
    // Wallet-folder private claim included in block 17053 (2 of 6):
    L.receiveCategory(includedOnChain, pendPrivateInc),
    L.statusLine(includedOnChain, pendPrivateInc),
    // Names Wallet claim included in block 17053 (0 of 6):
    L.receiveCategory(includedOnChain, pendNamesInc),
    L.visibleSchedules([includedOnChain], "claimable", true, true, pendNamesInc).length,
    L.visibleSchedules([includedOnChain], "closed", true, true, pendNamesInc).length,
    L.rowState(includedOnChain, pendNamesInc),
    L.statusLine(includedOnChain, pendNamesInc),
    // Names Wallet claim reorged back to waiting:
    L.receiveCategory(includedOnChain, pendNamesReorg),
    L.statusLine(includedOnChain, pendNamesReorg),
    // Once final (pending cleared): moves to Finished and shows "Fully claimed."
    L.receiveCategory(includedOnChain, pendNone),
    L.visibleSchedules([includedOnChain], "closed", true, true, pendNone).length,
    L.rowState(includedOnChain, pendNone),
    L.statusLine(includedOnChain, pendNone),
    // Main.qml wiring:
    qml.includes("readonly property var pendingClaimState:"),
    qml.includes("Logic.visibleSchedules(schedules, \"claimable\", hasSigner, accountsLoaded, pendingClaimState)"),
    qml.includes("Logic.statusLine(root.selected, root.pendingClaimState)"),
    qml.includes("Logic.hasPendingClaimForSchedule(managed.modelData, root.pendingClaimState)"),
  ], [
    "claimable",
    1,
    0,
    "Included in block 17,053 (not final yet · 1 of 6 blocks)",
    "Included in block 17,053 (not final yet · 1 of 6 blocks).",
    false,
    "claimable",
    "Claim sent, waiting for the network.",
    "claimable",
    "Included in block 17,053 (not final yet · 2 of 6 blocks).",
    "claimable",
    1,
    0,
    "Included in block 17,053 (not final yet · 0 of 6 blocks)",
    "Included in block 17,053 (not final yet · 0 of 6 blocks).",
    "claimable",
    "Claim sent, waiting for the network.",
    "closed",
    1,
    "Fully claimed",
    "Fully claimed.",
    true,
    true,
    true,
    true,
  ]);

  // Item 4: Every signer change (disconnect Names, connect Names, open folder, stop using folder,
  // restart where wallet folder reopens after first list reply) reloads / preserves schedules cleanly.
  const discBlock = qml.slice(qml.indexOf("function onDisconnected()"), qml.indexOf("function discoverOnce()"));
  const readChainBlockQ = qml.slice(qml.indexOf("function readChain()"), qml.indexOf("Timer { id: listRetryTimer"));
  const openBlockQ = qml.slice(qml.indexOf("function openWalletFolder("), qml.indexOf("function closeWalletFolder("));
  const closeBlockQ = qml.slice(qml.indexOf("function closeWalletFolder("), qml.indexOf("function chooseConnectNames("));
  const connectBlockQ = qml.slice(qml.indexOf("function connectNames("), qml.indexOf("function openWalletSetup("));
  const roRow = mkSched(1, ADDR_KNOWN, ACCT_ME, 100, 0, 100, { read_only: true });
  const walletRow = mkSched(1, ADDR_KNOWN, ACCT_ME, 100, 0, 100, { read_only: false });
  check("Job Q #4: Disconnect Names Wallet and every signer change (including restart auto-reopen) reloads schedules without staying empty", [
    // 1. Disconnect Names Wallet: restores read-only rows, calls readChain(true) after set_accounts("[]"), never resets scan.
    discBlock.includes("Logic.readOnlySchedulesFromCache(allScannedSchedules, [])"),
    discBlock.includes("readChain(true)"),
    discBlock.includes("if (chainOpen && !scanStarted) startScan()"),
    discBlock.includes("resetScan()"),
    // 2. Connect Names Wallet: populates matching schedules immediately and calls readChain(); reloads on cancel/fail if empty.
    namesReadBlockQ.includes("Logic.schedulesForWalletSwitch("),
    namesReadBlockQ.includes("readChain()"),
    connectBlockQ.includes("if (!root.hasSigner && root.schedules.length === 0) readChain(true)"),
    // 3. Open wallet folder: populates matching schedules immediately and calls readChain.
    openBlockQ.includes("Logic.schedulesForWalletSwitch(allScannedSchedules, accounts, r.cached_schedules)"),
    openBlockQ.includes("readChain(false, gotWalletAccounts)"),
    // 4. Stop using folder: restores read-only rows and calls readChain(true).
    closeBlockQ.includes("Logic.readOnlySchedulesFromCache(allScannedSchedules, r.cached_schedules)"),
    closeBlockQ.includes("readChain(true)"),
    // 5. Restart where wallet folder reopens by itself after the first list reply:
    L.signerRestoredNeedsListReload([], true),
    L.signerRestoredNeedsListReload([roRow], true),
    L.signerRestoredNeedsListReload([walletRow], false),
    L.signerRestoredNeedsListReload([walletRow], true),
    readChainBlockQ.includes("if (Logic.signerRestoredNeedsListReload(root.schedules, root.listLoadedOnce))"),
    readChainBlockQ.includes("readChain(true, gotAccounts)"),
    // 6. scanNeedsListReload catches 0-row view when disk scan has matching rows (even if listLoadedOnce=true), without looping at incoming=0.
    L.scanNeedsListReload({ ok: true, done: true, known: 259, incoming: 12, changed: false, found: [] }, 0, true, true),
    L.scanNeedsListReload({ ok: true, done: true, known: 259, incoming: 0, changed: false, found: [] }, 0, false, true),
    L.scanNeedsListReload({ ok: true, done: true, known: 259, incoming: 0, changed: false, found: [] }, 0, true, true),
  ], [
    true,
    true,
    true,
    false,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    false,
    true,
    true,
    true,
    true,
    false,
  ]);
}

// ── Job R: live round 11 fixes (Vest 0.11.0) ───────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const logicSrc = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");
  const TX_FULL = "c056f40123456789abcdef0123456789abcdef0123456789abcdef01234513f4";
  const wantWait = "Sent · transaction c056f4…13f4 · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.";
  const namesConfirm = { id: "769", isPrivate: false, needsHolding: false, fee: { ok: true } };
  const namesSetupConfirm = { id: "769", isPrivate: false, needsHolding: true, needsAtaSetup: true, fee: { ok: true } };
  const sentReq = { request: "req-1", state: "sent", tx: TX_FULL, scheduleId: "769" };
  const pendingReq = { request: "req-1", state: "pending", scheduleId: "769" };
  const actSent = L.ataSetupSheetActionState(namesConfirm, null, null, sentReq);
  const actSetupSent = L.ataSetupSheetActionState(namesSetupConfirm, null, null, sentReq);
  const actPending = L.ataSetupSheetActionState(namesConfirm, null, null, pendingReq);
  const sched769 = { id: 769, token: "00".repeat(32), claimable: "3", claimable_display: "3 Names", claimed: "0", total: "3" };
  check("Job R #1: Names-mode sent waiting text matches wallet-folder mode from the moment of sending everywhere", [
    L.requestLine(sentReq, "the claim"),
    L.requestLine(sentReq, "the holding set-up"),
    L.requestLine(sentReq, "the account set-up"),
    L.privatePhaseLine(sentReq, Date.now(), true),
    L.privatePhaseLine({ state: "running", phase: "confirm", tx: TX_FULL }, Date.now(), true),
    L.privateBusyLabel(sentReq),
    L.privateBusyLabel({ state: "running", phase: "confirm", tx: TX_FULL }),
    L.writeProgress(sentReq, "the cancel").line,
    actSent.showConfirmClaimButton,
    actSent.showCloseButton,
    actSent.showDontClaimButton,
    actSetupSent.showSetupButton,
    actSetupSent.showCloseButton,
    actPending.showConfirmClaimButton,
    actPending.showCloseButton,
    // Even after closing the sheet (confirm === null), schedule row still tracks the sent Names claim.
    L.rowState(sched769, { claimRequest: sentReq, confirm: null }),
    // Neither Main.qml nor logic.mjs shows the old "Waiting for its block…" / "Sent; waiting for a block…" text.
    qml.includes("Waiting for its block"),
    logicSrc.includes("Waiting for its block"),
    logicSrc.includes("Sent; waiting for a block"),
    qml.includes('objectName: "vest.claimStatusCopyTx"'),
    qml.includes('objectName: ats.visible ? "vest.addTokenNamesStatusLine" : ""'),
  ], [
    wantWait,
    wantWait,
    wantWait,
    wantWait,
    wantWait,
    "Sent",
    "Sent",
    wantWait,
    false,
    true,
    false,
    false,
    true,
    true,
    false,
    "claim sent, waiting for the network",
    false,
    false,
    false,
    true,
    true,
  ]);

  // Item 2: Wallet-folder simulated fee wording explains base-fee movement with reserve cap,
  // and txFeeSuffix appends the fee actually charged on chain when the module read it.
  const wfFeeWithReserve = L.walletPublicFee({
    claimable: "3",
    estimated_fee: "770480",
    estimated_fee_display: "770,480 LEZ",
    fee_reserve: "961552",
    fee_reserve_display: "961,552 LEZ",
    fee_simulated: true,
    fee_covered: true,
    fee_available_display: "5,000,000 LEZ",
  }, 0);
  const wfFeeNoReserve = L.walletPublicFee({
    claimable: "3",
    estimated_fee: "770480",
    estimated_fee_display: "770,480 LEZ",
    fee_simulated: true,
    fee_covered: true,
    fee_available_display: "5,000,000 LEZ",
  }, 0);
  check("Job R #2: wallet-folder fee sheet states base-fee movement + reserve cap and landed result shows fee charged", [
    wfFeeWithReserve.fee,
    wfFeeNoReserve.fee,
    L.txFeeSuffix({ tx: { hash: TX_FULL, fee_charged: "866016", fee_charged_display: "866,016 LEZ" } }, 0),
    L.txFeeSuffix({ tx: { hash: TX_FULL, fee_charged: "866016" } }, 0),
    L.txFeeSuffix({ tx: { hash: TX_FULL } }, 0),
    L.txFeeSuffix(null, 0),
    qml.includes("Logic.txFeeSuffix(r, root.nativeDecimals)"),
    qml.includes("Logic.txFeeSuffix(res, root.nativeDecimals)"),
  ], [
    "770,480 LEZ now (at most 961,552 LEZ if the network fee rises before it is included)",
    "770,480 LEZ now (may change if the network fee moves before it is included)",
    " · fee 866,016 LEZ",
    " · fee 866,016 LEZ",
    "",
    "",
    true,
    true,
  ]);

  // Item 3: Names-mode fee line says "About … Names Wallet shows the exact fee before you approve."
  // and fee check notes Names Wallet may hold more, without printing bare "ok" unless Vest's reserve is covered.
  const namesEstWithReserve = L.namesPublicFee({
    claimable: "3",
    estimated_fee: "783040",
    estimated_fee_display: "783,040 LEZ",
    fee_reserve: "977280",
    fee_needed: "977280",
    fee_simulated: true,
    fee_covered: true,
    fee_available: "4757832",
    fee_available_display: "4,757,832 LEZ",
  }, "4Afz", 0);
  const namesEstNoReserve = L.namesPublicFee({
    claimable: "3",
    estimated_fee: "783040",
    estimated_fee_display: "783,040 LEZ",
    fee_simulated: true,
    fee_covered: true,
    fee_available: "4757832",
    fee_available_display: "4,757,832 LEZ",
  }, "4Afz", 0);
  const namesEstBelowReserve = L.namesPublicFee({
    claimable: "3",
    estimated_fee: "783040",
    estimated_fee_display: "783,040 LEZ",
    fee_reserve: "977280",
    fee_needed: "977280",
    fee_needed_display: "977,280 LEZ",
    fee_simulated: true,
    fee_covered: true,
    fee_available: "800000",
    fee_available_display: "800,000 LEZ",
    short_by: "177280",
    short_by_display: "177,280 LEZ",
  }, "4Afz", 0);
  const namesEstNoBalance = L.namesPublicFee({
    claimable: "3",
    estimated_fee: "783040",
    estimated_fee_display: "783,040 LEZ",
    fee_reserve: "977280",
    fee_needed: "977280",
    fee_simulated: true,
    fee_covered: null,
  }, "4Afz", 0);
  check("Job R #3: Names-mode fee line says About and fee check warns Names Wallet may hold more (no bare ok without reserve)", [
    namesEstWithReserve.fee,
    namesEstWithReserve.status,
    namesEstWithReserve.ok,
    namesEstWithReserve.alarm,
    namesEstNoReserve.status,
    namesEstNoReserve.status.includes("ok"),
    namesEstBelowReserve.alarm,
    namesEstBelowReserve.ok,
    namesEstBelowReserve.status.includes("ok"),
    namesEstNoBalance.status,
    namesEstNoBalance.status.includes("ok"),
  ], [
    "About 783,040 LEZ. Names Wallet shows the exact fee before you approve.",
    "Fee check: ok (holds 4,757,832 LEZ; Names Wallet may hold more than the fee while the call runs)",
    true,
    false,
    "Fee check: holds 4,757,832 LEZ; Names Wallet may hold more than the fee while the call runs",
    false,
    true,
    true,
    false,
    "Names Wallet may hold more than the fee while the call runs.",
    false,
  ]);

  // Item 4: Names Wallet requests persist across a Vest restart and resume with watch + withdraw.
  const savedClaimJson = L.serializePendingNamesRequest("claim", { request: "req-99", state: "pending" }, {
    id: "769",
    amount: "3",
    amountDisplay: "3 Names",
    destAccount: "DSW6CC1111111111111111111111111111111111111",
    feePayer: "4Afz1111111111111111111111111111111111111111",
    isToken: true,
    isAta: false,
    tokenName: "Names",
    allClaimed: true,
  });
  const parsedClaim = L.parsePendingNamesRequest(savedClaimJson);
  const resumedConfirm = L.resumedNamesConfirm(parsedClaim, null);
  const resumedReqPending = { request: parsedClaim.request, state: parsedClaim.state, scheduleId: parsedClaim.id };
  const resumedReqSent = { request: parsedClaim.request, state: "sent", tx: TX_FULL, scheduleId: parsedClaim.id };
  const resumedSentActions = L.ataSetupSheetActionState(resumedConfirm, null, null, resumedReqSent);
  const savedSetupJson = L.serializePendingNamesRequest("setup", { request: "req-100", state: "pending" }, {
    id: "42",
    tokenName: "Names",
    needsAtaSetup: true,
    ataAccount: "ATA11111111111111111111111111111111111111111",
  });
  const parsedSetup = L.parsePendingNamesRequest(savedSetupJson);
  const resumedSetupConfirm = L.resumedNamesConfirm(parsedSetup, null);
  check("Job R #4: Names Wallet requests serialize/parse/resume with Waiting + Withdraw across restart", [
    parsedClaim.kind,
    parsedClaim.request,
    parsedClaim.id,
    parsedClaim.amountDisplay,
    resumedConfirm.resumed,
    resumedConfirm.id,
    resumedConfirm.amountDisplay,
    L.requestLine(resumedReqPending, L.resumedNamesWhat(parsedClaim)),
    L.claimWithdrawShown("claim", resumedReqPending, false),
    L.claimCancelShown("claim", resumedReqPending),
    L.requestLine(resumedReqSent, L.resumedNamesWhat(parsedClaim)),
    resumedSentActions.showConfirmClaimButton,
    resumedSentActions.showCloseButton,
    L.claimWithdrawShown("claim", resumedReqSent, false),
    resumedSetupConfirm.needsHolding,
    resumedSetupConfirm.needsAtaSetup,
    L.resumedNamesWhat(parsedSetup),
    L.resumedNamesWhat({ kind: "write", actionKind: "cancel" }),
    L.resumedNamesWhat({ kind: "add_token", label: "Names" }),
    L.isUnknownNamesRequestError("unknown request: req-99"),
    L.isUnknownNamesRequestError("request not found"),
    L.isUnknownNamesRequestError("Names Wallet is locked"),
    L.parsePendingNamesRequest(""),
    L.parsePendingNamesRequest("{not json"),
    L.serializePendingNamesRequest("claim", {}, {}),
    qml.includes("function savePendingNamesRequest("),
    qml.includes("function clearPendingNamesRequest("),
    qml.includes("function maybeResumeNamesRequest("),
    qml.includes("function withdrawResumedNamesRequest("),
    qml.includes('objectName: "vest.resumedNamesRequestCard"'),
    qml.includes('objectName: "vest.resumedNamesWithdrawLink"'),
    qml.includes("pending_names_request"),
  ], [
    "claim",
    "req-99",
    "769",
    "3 Names",
    true,
    "769",
    "3 Names",
    "Waiting for you to approve the claim in Names Wallet.",
    true,
    false,
    "Sent · transaction c056f4…13f4 · waiting for the network to include it (10+ minutes on this network). You can close this; Vest keeps checking.",
    false,
    true,
    false,
    true,
    true,
    "the holding set-up",
    "the cancel",
    "setting up your Names account",
    true,
    true,
    false,
    null,
    null,
    "",
    true,
    true,
    true,
    true,
    true,
    true,
    true,
  ]);
}

// ── Job T: live round 12 fixes (Vest 0.11.0) ───────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const BEN_HEX = "11".repeat(32);
  const DEST_HEX = "22".repeat(32);
  const TOK_HEX = "33".repeat(32);
  const ATA_B58 = L.base58Of("44".repeat(32));
  const TOK_B58 = L.base58Of(TOK_HEX);
  const BEN_B58 = L.base58Of(BEN_HEX);
  const DEST_B58 = L.base58Of(DEST_HEX);
  const schedTok = {
    id: 769,
    kind: "linear",
    token: TOK_HEX,
    token_base58: TOK_B58,
    tokenLabel: "Names",
    beneficiary: BEN_HEX,
    creator: "55".repeat(32),
    total: "3",
    claimed: "0",
    claimable: "3",
    claimable_display: "3 Names",
    locked: "0",
  };

  // Item 1a: Wallet-folder public claim sheet before and after dry-run fee arrives.
  const fastPublic = {
    schedule: 769,
    claimable: "3",
    claimable_display: "3 Names",
    is_token: true,
    token_name: "Names",
    destination: "Public/" + DEST_B58,
    destination_is_ata: false,
    fee_simulated: false,
    fee_pending: true,
  };
  const beforePublic = L.walletPublicConfirmBeforeFee(schedTok, fastPublic, {
    toArg: "",
    tokDest: DEST_B58,
    setupJustDone: null,
    receiverToken: null,
  });
  const afterPublicOk = L.walletPublicConfirmAfterFee(beforePublic, {
    ok: true,
    summary: {
      claimable: "3",
      claimable_display: "3 Names",
      estimated_fee: "770480",
      estimated_fee_display: "770,480 LEZ",
      fee_reserve: "961552",
      fee_reserve_display: "961,552 LEZ",
      fee_simulated: true,
      fee_covered: true,
      fee_available_display: "5,000,000 LEZ",
    },
  }, 0, BEN_HEX);
  const afterPublicShort = L.walletPublicConfirmAfterFee(beforePublic, {
    ok: true,
    summary: {
      claimable: "3",
      claimable_display: "3 Names",
      estimated_fee: "770480",
      estimated_fee_display: "770,480 LEZ",
      fee_reserve: "961552",
      fee_reserve_display: "961,552 LEZ",
      fee_simulated: true,
      fee_covered: false,
      fee_available_display: "100,000 LEZ",
      short_by: "861552",
      short_by_display: "861,552 LEZ",
    },
  }, 0, BEN_HEX);
  const afterPublicErr = L.walletPublicConfirmAfterFee(beforePublic, {
    ok: false,
    error: "RPC unavailable",
  }, 0, BEN_HEX);
  const zeroPublic = L.walletPublicConfirmBeforeFee(schedTok, {
    claimable: "0",
    claimable_display: "0 Names",
    destination: "Public/" + DEST_B58,
  }, {});

  // Item 1b: Wallet-folder ATA set-up sheet before and after dry-run fee arrives.
  const fastAtaPlan = {
    signer: "wallet",
    definition: TOK_B58,
    symbol: "Names",
    ready: false,
    is_ata: true,
    owner: BEN_B58,
    account: ATA_B58,
    fee_payer: BEN_B58,
    fee_payer_balance_display: "5,000,000 LEZ",
    setup_fee: "450000",
    setup_fee_display: "450,000 LEZ",
    setup_reserve: "560000",
    setup_reserve_display: "560,000 LEZ",
    fee_simulated: false,
    covered: true,
  };
  const beforeAta = L.walletAtaSetupConfirmBeforeFee(schedTok, fastAtaPlan, {
    tokB58: TOK_B58,
    ownerB58: BEN_B58,
  });
  const afterAtaOk = L.walletAtaSetupConfirmAfterFee(beforeAta, Object.assign({}, fastAtaPlan, {
    ok: true,
    fee_simulated: true,
    setup_fee: "465192",
    setup_fee_display: "465,192 LEZ",
    setup_reserve: "580000",
    setup_reserve_display: "580,000 LEZ",
    covered: true,
  }), BEN_B58);
  const afterAtaShort = L.walletAtaSetupConfirmAfterFee(beforeAta, Object.assign({}, fastAtaPlan, {
    ok: true,
    fee_simulated: true,
    covered: false,
    short_by: "200000",
    short_by_display: "200,000 LEZ",
  }), BEN_B58);

  // Item 1c: Wallet-folder private claim sheet before and after dry-run fee arrives.
  const beforePriv = L.walletPrivateConfirmBeforeFee(schedTok, {
    claimable: "3",
    claimable_display: "3 Names",
    is_token: true,
    destination: "Private/" + DEST_B58,
    disclosure: "Privacy disclosure\nParagraph 1.",
  }, "Private/" + DEST_B58);
  const afterPrivOk = L.walletPrivateConfirmAfterFee(beforePriv, {
    ok: true,
    summary: {
      claimable: "3",
      claimable_display: "3 Names",
      beneficiary: BEN_HEX,
      beneficiary_base58: BEN_B58,
      estimated_fee: "5967500",
      estimated_fee_display: "5,967,500 LEZ",
      fee_reserve: "6200000",
      fee_reserve_display: "6,200,000 LEZ",
      fee_needed: "6200000",
      fee_needed_display: "6,200,000 LEZ",
      fee_available: "10000000",
      fee_available_display: "10,000,000 LEZ",
      fee_simulated: true,
      fee_covered: true,
      disclosure: "Privacy disclosure\nParagraph 1.",
    },
  }, 0, {}, BEN_HEX);

  const beginWalletBlockT = qml.slice(qml.indexOf("function beginWalletPublicClaim("), qml.indexOf("function recheckOpenAtaSheet("));
  const ataDoneBlockT = qml.slice(qml.indexOf("function confirmWalletAtaSetup("), qml.indexOf("function beginWalletPrivateClaim("));
  check("Job T #1: wallet-folder claim and set-up sheets open immediately with 'Estimating the fee…' and Claim disabled until dry run answers", [
    // Public claim before fee: amount + destination shown, fee says "Estimating the fee…", Claim disabled.
    beforePublic.amountDisplay,
    beforePublic.destAccount,
    beforePublic.checkingFee,
    beforePublic.feeText,
    beforePublic.fee.ok,
    L.confirmClaimButtonEnabled(beforePublic, null, null, null),
    // Public claim after fee (ok): simulated fee filled in, Claim enabled.
    afterPublicOk.checkingFee,
    afterPublicOk.feeText,
    afterPublicOk.fee.ok,
    L.confirmClaimButtonEnabled(afterPublicOk, null, null, null),
    // Public claim after fee (shortfall / error / zero): Claim stays disabled.
    afterPublicShort.checkingFee,
    L.confirmClaimButtonEnabled(afterPublicShort, null, null, null),
    afterPublicErr.checkingFee,
    afterPublicErr.feeText,
    L.confirmClaimButtonEnabled(afterPublicErr, null, null, null),
    zeroPublic.checkingFee,
    L.confirmClaimButtonEnabled(zeroPublic, null, null, null),
    // Set-up sheet before fee: fixed address known, fee says "Estimating the fee…", Set-up button disabled.
    beforeAta.ataAccount,
    beforeAta.checkingFee,
    beforeAta.feeText,
    L.setupHoldingButtonEnabled(beforeAta, null),
    // Set-up sheet after fee (ok / shortfall): Set-up button enables only when covered.
    afterAtaOk.checkingFee,
    afterAtaOk.feeText.includes("465,192 LEZ now (at most 580,000 LEZ"),
    L.setupHoldingButtonEnabled(afterAtaOk, null),
    afterAtaShort.checkingFee,
    L.setupHoldingButtonEnabled(afterAtaShort, null),
    // Private claim before & after fee: disabled while estimating, enabled once covered.
    beforePriv.checkingFee,
    beforePriv.feeText,
    L.confirmClaimButtonEnabled(beforePriv, null, null, null),
    afterPrivOk.checkingFee,
    L.confirmClaimButtonEnabled(afterPrivOk, null, null, null),
    // Main.qml fast-sheet wiring & post-setup ordering (startWalletPublicClaimSummary before readAccounts/readTokenHoldings).
    beginWalletBlockT.includes("simulate: false"),
    beginWalletBlockT.includes("Logic.walletAtaSetupConfirmBeforeFee("),
    beginWalletBlockT.includes("Logic.walletAtaSetupConfirmAfterFee("),
    beginWalletBlockT.includes("Logic.walletPublicConfirmBeforeFee("),
    beginWalletBlockT.includes("Logic.walletPublicConfirmAfterFee("),
    ataDoneBlockT.indexOf("startWalletPublicClaimSummary(") < ataDoneBlockT.indexOf("readAccounts()"),
    qml.includes("Logic.confirmClaimButtonEnabled(root.confirm, root.walletSendJob, root.walletPrivateJob, root.claimRequest)"),
    qml.includes("Logic.setupHoldingButtonEnabled(root.confirm, root.walletSendJob)"),
  ], [
    "3 Names",
    DEST_B58,
    true,
    "Estimating the fee…",
    false,
    false,
    false,
    "770,480 LEZ now (at most 961,552 LEZ if the network fee rises before it is included)",
    true,
    true,
    false,
    false,
    false,
    "Couldn't check the fee",
    false,
    false,
    false,
    ATA_B58,
    true,
    "Estimating the fee…",
    false,
    false,
    true,
    true,
    false,
    false,
    true,
    "Estimating the fee…",
    false,
    false,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
  ]);

  // Item 2: "Stop using this folder" while Names Wallet is also connected goes straight to
  // Names Wallet's rows without flashing the 196 read-only rows.
  const NAMES_A = "aa".repeat(32);
  const NAMES_B = "bb".repeat(32);
  const OTHER_ACCT = "cc".repeat(32);
  const pool196 = [];
  for (let i = 0; i < 196; i++) {
    const ben = i < 2 ? (i === 0 ? NAMES_A : NAMES_B) : OTHER_ACCT;
    pool196.push({
      id: "sched-" + i,
      address: (i < 16 ? "0" : "") + i.toString(16) + "00".repeat(31),
      address_base58: L.base58Of((i < 16 ? "0" : "") + i.toString(16) + "00".repeat(31)),
      beneficiary: ben,
      creator: OTHER_ACCT,
      cancel_authority: OTHER_ACCT,
      milestone_authority: OTHER_ACCT,
      total: "100",
      claimed: "0",
      claimable: "100",
      locked: "0",
      read_only: true,
      mine: { beneficiary: false, creator: false, cancel_authority: false, milestone_authority: false },
    });
  }
  const namesGranted = L.grantedRows([
    { account: "Public/" + L.base58Of(NAMES_A), account_kind: "public" },
    { account: "Public/" + L.base58Of(NAMES_B), account_kind: "public" },
  ]);
  const closeWithNames = L.schedulesAfterCloseWallet(pool196, [], true, namesGranted);
  const closeWithoutNames = L.schedulesAfterCloseWallet(pool196, [], false, []);
  const closeBlockT = qml.slice(qml.indexOf("function closeWalletFolder("), qml.indexOf("function chooseConnectNames("));
  check("Job T #2: Stop using this folder with Names Wallet connected goes straight to Names Wallet's rows (no 196-row read-only flash)", [
    closeWithNames.mode,
    closeWithNames.rows.length,
    closeWithNames.accountsLoaded,
    closeWithNames.readChainNow,
    closeWithNames.pool.length,
    L.visibleSchedules(closeWithNames.rows, "claimable", true, closeWithNames.accountsLoaded).length,
    L.visibleRecipientSchedules(closeWithNames.rows, true, closeWithNames.accountsLoaded).length,
    closeWithoutNames.mode,
    closeWithoutNames.rows.length,
    closeWithoutNames.readChainNow,
    L.visibleSchedules(closeWithoutNames.rows, "claimable", false, false).length,
    closeBlockT.includes("Logic.schedulesAfterCloseWallet("),
    closeBlockT.includes("if (nextAfterClose.readChainNow) readChain(true)"),
  ], [
    "names",
    2,
    true,
    false,
    196,
    2,
    2,
    "readonly",
    196,
    true,
    196,
    true,
    true,
  ]);

  // Item 3: Settings shows the Names Wallet panel with "Disconnect Names Wallet" right after
  // stopping the wallet folder when Names Wallet is the connected signer.
  const panelNamesAfterStop = L.settingsSignerPanelState(false, false, "connected");
  const panelWalletOpen = L.settingsSignerPanelState(true, false, "connected");
  const panelUserExpandedWallet = L.settingsSignerPanelState(false, true, "connected");
  const panelReadOnly = L.settingsSignerPanelState(false, false, "disconnected");
  const openBlockT = qml.slice(qml.indexOf("function openWalletFolder("), qml.indexOf("function closeWalletFolder("));
  const namesReadBlockT = qml.slice(qml.indexOf("function namesAccountsRead("), qml.indexOf("function retryBalances("));
  check("Job T #3: Settings shows Names Wallet panel with 'Disconnect Names Wallet' when Names Wallet is the connected signer", [
    panelNamesAfterStop.namesChosen,
    panelNamesAfterStop.walletChosen,
    panelNamesAfterStop.showNamesPanel,
    panelNamesAfterStop.showWalletPanel,
    panelNamesAfterStop.showDisconnectNames,
    panelWalletOpen.namesChosen,
    panelWalletOpen.walletChosen,
    panelWalletOpen.showNamesPanel,
    panelWalletOpen.showWalletPanel,
    panelWalletOpen.showDisconnectNames,
    panelUserExpandedWallet.walletChosen,
    panelUserExpandedWallet.showWalletPanel,
    panelReadOnly.namesChosen,
    panelReadOnly.showNamesPanel,
    panelReadOnly.showDisconnectNames,
    closeBlockT.includes("settingsWalletExpanded = false"),
    openBlockT.includes("settingsWalletExpanded = false"),
    namesReadBlockT.includes("settingsWalletExpanded = false"),
    qml.includes("Logic.settingsSignerPanelState(root.walletFolderMode, root.settingsWalletExpanded, root.namesState)"),
  ], [
    true,
    false,
    true,
    false,
    true,
    false,
    true,
    false,
    true,
    false,
    true,
    true,
    true,
    true,
    false,
    true,
    true,
    true,
    true,
  ]);

  // Item 7: Fast missing-Names-Wallet detection, distinct not-installed vs installed-but-slow
  // messages, zero retries when not installed, no "Open Names Wallet" button when not installed,
  // and bounded <= 20s wait when installed but slow.
  const pkgsOnlyVest = JSON.stringify([
    { name: "vesting", type: "core", category: "finance" },
    { name: "vesting_ui", type: "ui_qml", category: "finance" },
  ]);
  const pkgsWithNames = JSON.stringify([
    { name: "vesting", type: "core", category: "finance" },
    { name: "names", type: "core", category: "wallet", displayName: "Names" },
  ]);
  const parsedOnlyVest = L.parseInstalledPackages(pkgsOnlyVest);
  const parsedDoubleEncoded = L.parseInstalledPackages(JSON.stringify(pkgsOnlyVest));
  const parsedWithNames = L.parseInstalledPackages(pkgsWithNames);
  const parsedUnavailable = L.parseInstalledPackages("");
  const parsedEmpty = L.parseInstalledPackages("[]");

  let ipcCallsWhenNotInstalled = 0;
  let stateWhenNotInstalled = "";
  const sdkNone = SDK.create({
    wallets: parsedOnlyVest.packages,
    call: () => { ipcCallsWhenNotInstalled += 1; return true; },
    later: (f) => f(),
  });
  sdkNone.check({}, (w) => { stateWhenNotInstalled = w.state; });

  const notInstFromPkg = L.classifyNamesConnectFailure({ none: true }, "not_installed", "none");
  const notInstFromProbe = L.classifyNamesConnectFailure({ timedOut: true }, "unknown", "missing");
  const slowWhenInstalled = L.classifyNamesConnectFailure({ timedOut: true }, "installed", "checking");
  const unclearWhenInstalled = L.classifyNamesConnectFailure({ unclear: true, error: SDK.WORDS.restarting }, "installed", "disconnected");
  const namesWalletQml = readFileSync(new URL("./qml/NamesWallet.qml", import.meta.url), "utf8");
  check("Job T #7: missing Names Wallet detected immediately with distinct message, no Open Names Wallet button, and <=20s slow cap", [
    parsedOnlyVest.known,
    parsedOnlyVest.hasWallet,
    parsedDoubleEncoded.known && !parsedDoubleEncoded.hasWallet,
    parsedWithNames.known,
    parsedWithNames.hasWallet,
    parsedUnavailable.known,
    parsedEmpty.known,
    stateWhenNotInstalled,
    ipcCallsWhenNotInstalled,
    notInstFromPkg.kind,
    notInstFromPkg.text,
    notInstFromPkg.showOpenNames,
    notInstFromPkg.showUseWalletFolder,
    notInstFromProbe.kind,
    notInstFromProbe.text === L.NAMES_NOT_INSTALLED_LINE,
    notInstFromProbe.showOpenNames,
    slowWhenInstalled.kind,
    slowWhenInstalled.text !== notInstFromPkg.text,
    slowWhenInstalled.showCheckAgain,
    slowWhenInstalled.showOpenNames,
    unclearWhenInstalled.kind,
    L.NAMES_PROBE_TIMEOUT_MS <= 5000,
    L.NAMES_SLOW_TIMEOUT_MS <= 20000,
    L.showOpenNamesOnConnectError("not_installed", "not_installed", "none"),
    L.showOpenNamesOnConnectError("not_installed", "unknown", "missing"),
    L.showOpenNamesOnConnectError("slow", "installed", "disconnected"),
    qml.includes('callModuleAsync("package_manager", "getInstalledPackages"'),
    qml.includes("vest.settingsConnectError"),
    qml.includes("vest.settingsConnectUseWalletLink"),
    qml.includes("vest.bannerConnectError"),
    qml.includes("Logic.showOpenNamesOnConnectError(root.connectErrorKind, root.namesInstallState, root.namesState)"),
    namesWalletQml.includes("property var installedPackages: null"),
    namesWalletQml.includes("property bool fastProbe: false"),
    namesWalletQml.includes("function cancelProbe()"),
  ], [
    true,
    false,
    true,
    true,
    true,
    false,
    false,
    "none",
    0,
    "not_installed",
    "Names Wallet isn't installed in this Basecamp. Install it from the package manager, or use a LEZ wallet folder.",
    false,
    true,
    "not_installed",
    true,
    false,
    "slow",
    true,
    true,
    true,
    "slow",
    true,
    true,
    false,
    false,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
  ]);

  // Item 8: Add by code on an already-listed schedule changes nothing except selecting it,
  // says "It's already in your list.", and a schedule with no number never displays as "Schedule 0".
  const roAddr = "7VZTQDz6P5Z2a6Q5r7P3n8M2k4J9h6G1f5D8c2B4EDaM";
  const roRow = {
    id: roAddr,
    address: "aa".repeat(32),
    address_base58: roAddr,
    read_only: true,
    kind: "linear",
    total_display: "100 LEZ",
    claimable: "100",
    claimable_display: "100 LEZ",
    mine: { beneficiary: false, creator: false, cancel_authority: false, milestone_authority: false },
  };
  const roRowBrokenId0 = { ...roRow, id: 0 };
  const unnumberedRow = { id: "", address_base58: roAddr, kind: "linear", total_display: "100 LEZ" };
  const listBefore = [
    { id: "Other111111111111111111111111111111111111111", address_base58: "Other111111111111111111111111111111111111111", read_only: true },
    roRow,
  ];
  const foundExisting = L.findScheduleByCode(listBefore, roAddr);
  const foundWithTokenHint = L.findScheduleByCode(listBefore, roAddr + " token:FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y");
  const afterUpsertAlready = L.upsertScheduleRow(listBefore, { ...roRowBrokenId0, already_in_list: true });
  const afterUpsertBogus0 = L.upsertScheduleRow(listBefore, roRowBrokenId0);
  const doImportBlock = qml.slice(qml.indexOf("function doImport("), qml.indexOf("// ── Claiming"));
  check("Job T #8: adding an existing schedule keeps its order/label and unnumbered schedules never show as Schedule 0", [
    foundExisting !== null && foundExisting.id === roAddr,
    foundWithTokenHint !== null && foundWithTokenHint.id === roAddr,
    L.scheduleName(roRow),
    L.scheduleHeading(roRow),
    L.scheduleName(roRowBrokenId0),
    L.scheduleHeading(roRowBrokenId0),
    L.scheduleName(unnumberedRow),
    L.scheduleHeading(unnumberedRow),
    afterUpsertAlready.length,
    afterUpsertAlready[1].id,
    afterUpsertBogus0[1].id,
    doImportBlock.includes("Logic.findScheduleByCode(schedules, importField.text)"),
    doImportBlock.includes("It's already in your list."),
    doImportBlock.includes("r.already_in_list === true"),
  ], [
    true,
    true,
    "Schedule 7VZTQD…EDaM",
    "Schedule 7VZTQD…EDaM",
    "Schedule 7VZTQD…EDaM",
    "Schedule 7VZTQD…EDaM",
    "Schedule 7VZTQD…EDaM",
    "Schedule 7VZTQD…EDaM",
    2,
    roAddr,
    roAddr,
    true,
    true,
    true,
  ]);

  // Item 9: Clicking a schedule row in a long list (e.g. 211 rows, detail ~11,000 px below)
  // scrolls the detail card into view; no-ops if detail is already fully in the viewport.
  const scrollDownToDetail = L.scrollDetailTargetY(11200, 11700, 120, 720, 12100);
  const scrollAlreadyVisible = L.scrollDetailTargetY(200, 600, 100, 720, 1200);
  const scrollClampedMax = L.scrollDetailTargetY(11800, 12050, 0, 720, 12100);
  check("Job T #9: choosing a row scrolls schedule detail card into view", [
    scrollDownToDetail,
    scrollAlreadyVisible,
    scrollClampedMax,
    qml.includes("function selectRecipientRow(id)"),
    qml.includes("function scrollDetailIntoView()"),
    qml.includes("Logic.scrollDetailTargetY("),
    (qml.match(/onPressed: root\.selectRecipientRow\(modelData\.id\)/g) || []).length,
    qml.includes('objectName: "vest.backToListLink"'),
  ], [
    11176,
    null,
    11380,
    true,
    true,
    true,
    3,
    true,
  ]);

  // Item 10: With no signer, Settings → Tokens / AddTokenSheet disables "Set up your account for …",
  // shows the plain no-signer line, and never shows a "0 LEZ" fee estimate.
  const noSignerPlan = {
    signer: "names",
    no_signer: true,
    definition: "5H5sQ1f2W3r4T5y6U7i8O9p0A1s2D3f4G5h6J7k8L9m",
    name: "Names",
    symbol: "Names",
    ready: false,
    owner: null,
    account: null,
    fee_payer: null,
    covered: false,
  };
  const viewNoSignerExplicit = L.addTokenPlanView(noSignerPlan, 0, false);
  const viewNoSignerInferred = L.addTokenPlanView({ ...noSignerPlan, no_signer: undefined }, 0);
  const viewZeroFeeNames = L.addTokenPlanView({
    signer: "names",
    definition: noSignerPlan.definition,
    name: "Names",
    ready: false,
    owner: "Owner111111111111111111111111111111111111111",
    account: "Ata11111111111111111111111111111111111111111",
    setup: { program: "P" },
    setup_fee: "0",
    setup_reserve: "0",
  }, 0, true);
  check("Job T #10: no-signer token setup disables button, shows no-signer line, and never shows 0 LEZ fee", [
    viewNoSignerExplicit.canProceed,
    viewNoSignerExplicit.stepsLine,
    viewNoSignerExplicit.feeLine,
    viewNoSignerInferred.canProceed,
    viewNoSignerInferred.stepsLine === L.NO_SIGNER_TOKEN_SETUP_LINE,
    viewNoSignerInferred.feeLine,
    viewZeroFeeNames.feeLine,
    qml.includes("Logic.addTokenPlanView(root.addTokenSheet.plan, root.nativeDecimals, root.hasSigner)"),
    qml.includes("if (!hasSigner) return"),
  ], [
    false,
    "A signer is needed to set up a token account. Connect Names Wallet or use a LEZ wallet folder.",
    "",
    false,
    true,
    "",
    "",
    true,
    true,
  ]);

  // Item 11: "Stop using this folder" shows ONLY when a wallet folder is actually open
  // (never after a failed wallet-folder open).
  check("Job T #11: 'Stop using this folder' shows only when a wallet folder is actually open", [
    L.showStopFolderControl(false),
    L.showStopFolderControl(true),
    L.showStopFolderControl(null),
    qml.includes("visible: Logic.showStopFolderControl(root.walletFolderOpen)"),
    !qml.includes("visible: !root.walletFolderOpen && root.walletFolderMode"),
  ], [
    false,
    true,
    false,
    true,
    true,
  ]);

  // Item 12: Read-only Unvested tab subtitle & top read-only line when no signer is connected.
  check("Job T #12: read-only mode shows neutral Unvested subtitle and top read-only line", [
    L.unvestedSubtitle(false),
    L.unvestedSubtitle(true),
    L.readOnlyTopLine(false),
    L.readOnlyTopLine(true),
    qml.includes('objectName: "vest.readOnlyTopLine"'),
    qml.includes("Logic.readOnlyTopLine(root.hasSigner)"),
    qml.includes("Logic.unvestedSubtitle(root.hasSigner)"),
  ], [
    "Schedules on the chain that have not fully unlocked yet.",
    "These pay you later: nothing to claim yet.",
    "Read-only view: connect a signer to claim or create.",
    "",
    true,
    true,
    true,
  ]);
}

// ── Job V (Extra Items 15–19): clean-copy no-wallet / no-Names-Wallet fixes ────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const logicSrc = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");

  // Item 15: Add by code for a schedule NOT yet in the scan never shows "Schedule 0" in the row,
  // detail heading, or result line when its number is not known yet (read-only / no signer).
  const NEW_ADDR_B58 = "Epwu5K11111111111111111111111111111111112Mnj";
  const NEW_ADDR_HEX = "ab".repeat(32);
  const rawImportedNotListed = {
    id: 0,
    address: NEW_ADDR_HEX,
    address_base58: NEW_ADDR_B58,
    creator: "11".repeat(32),
    beneficiary: "22".repeat(32),
    token: "00".repeat(32),
    total: "100",
    total_display: "100 LEZ",
    claimed: "0",
    claimed_display: "0 LEZ",
    claimable: "100",
    claimable_display: "100 LEZ",
    locked: "0",
    locked_display: "0 LEZ",
    kind: { type: "linear", start: 0, end: 10 },
    mine: { beneficiary: false, creator: false, cancel_authority: false, milestone_authority: false },
  };
  const roNorm = L.normalizeRowForSigner(rawImportedNotListed, false);
  const afterUpsertNoSigner = L.upsertScheduleRow([], rawImportedNotListed, false);
  const importReplyNoSigner = { ok: true, id: 0, address_base58: NEW_ADDR_B58, schedule: rawImportedNotListed };
  const signedRow = L.normalizeRowForSigner({ ...rawImportedNotListed, id: 7, chain_id: 7 }, true);
  const earlierReply = { ok: true, id: 1000000002, number: 2, chain_id: 2, earlier: true, address_base58: NEW_ADDR_B58 };
  const doImportBlockV = qml.slice(qml.indexOf("function doImport("), qml.indexOf("// ── Claiming"));
  check("Job V #15: Add by code for an unlisted schedule never shows Schedule 0 in row, heading, or result line", [
    roNorm.read_only,
    roNorm.id,
    L.scheduleName(roNorm),
    L.scheduleHeading(roNorm),
    L.scheduleTitle(roNorm),
    afterUpsertNoSigner.length,
    afterUpsertNoSigner[0].read_only,
    afterUpsertNoSigner[0].id,
    L.importResultLine(importReplyNoSigner, afterUpsertNoSigner[0], NEW_ADDR_B58, false),
    L.importResultLine({ ok: true, id: 7, chain_id: 7, address_base58: NEW_ADDR_B58 }, signedRow, NEW_ADDR_B58, true),
    L.importResultLine(earlierReply, null, NEW_ADDR_B58, true),
    doImportBlockV.includes("Logic.importResultLine(r, inserted, a.account, root.hasSigner)"),
    qml.includes("Logic.normalizeRowForSigner(row, root.hasSigner)"),
    qml.includes("Logic.upsertScheduleRow(schedules, r.schedule, root.hasSigner)"),
  ], [
    true,
    NEW_ADDR_B58,
    "Schedule Epwu5K…2Mnj",
    "Schedule Epwu5K…2Mnj",
    "Schedule Epwu5K…2Mnj · evenly · 100 LEZ",
    1,
    true,
    NEW_ADDR_B58,
    "Added schedule Epwu5K…2Mnj.",
    "Added schedule 7 · Epwu5K…2Mnj.",
    "Added schedule 2 · Epwu5K…2Mnj · Earlier Vest.",
    true,
    true,
    true,
  ]);

  // Item 16: Detail's SignerNeeded "Connect Names Wallet" button shows "Checking Names Wallet…"
  // while checking (including on a second press) and shows the status/error line directly under its buttons.
  const stChecking = L.signerConnectStatus({ connecting: true, namesState: "none", connectError: "", connectErrorKind: "", namesInstallState: "not_installed" });
  const stNotInst = L.signerConnectStatus({ connecting: false, namesState: "none", connectError: L.NAMES_NOT_INSTALLED_LINE, connectErrorKind: "not_installed", namesInstallState: "not_installed" });
  const stSlow = L.signerConnectStatus({ connecting: false, namesState: "disconnected", connectError: L.NAMES_SLOW_LINE, connectErrorKind: "slow", namesInstallState: "installed" });
  const stAsking = L.signerConnectStatus({ connecting: false, namesState: "asking", connectError: "", connectErrorKind: "", namesInstallState: "installed" });
  const stIdle = L.signerConnectStatus({ connecting: false, namesState: "disconnected", connectError: "", connectErrorKind: "", namesInstallState: "unknown" });
  const signerNeededBlock = qml.slice(qml.indexOf("component SignerNeeded:"), qml.indexOf("component ResultLines:"));
  const connectBlockV = qml.slice(qml.indexOf("function connectNames("), qml.indexOf("function openWalletSetup("));
  check("Job V #16: SignerNeeded shows inline status line under buttons and 'Checking Names Wallet…' on every press", [
    stChecking.working,
    stChecking.busyLabel,
    stChecking.line,
    stChecking.alarm,
    stNotInst.working,
    stNotInst.line,
    stNotInst.alarm,
    stNotInst.showOpenNames,
    stNotInst.showCheckAgain,
    stSlow.line,
    stSlow.alarm,
    stSlow.showOpenNames,
    stSlow.showCheckAgain,
    stAsking.working,
    stAsking.line.includes("Names Wallet is open with the request"),
    stAsking.showCheckAgain,
    stIdle.working,
    stIdle.line,
    logicSrc.indexOf("export const CHECKING_NAMES_LABEL") < logicSrc.indexOf("export function signerConnectStatus("),
    signerNeededBlock.includes("Logic.signerConnectStatus("),
    signerNeededBlock.includes('sn.objectName + "Status"'),
    signerNeededBlock.includes("busyLabel: sn.connectStatus.busyLabel"),
    signerNeededBlock.includes("working: sn.connectStatus.working"),
    connectBlockV.includes("namesRecheckTimer"),
    connectBlockV.includes("connecting = true"),
  ], [
    true,
    "Checking Names Wallet…",
    "Checking Names Wallet…",
    false,
    false,
    L.NAMES_NOT_INSTALLED_LINE,
    true,
    false,
    false,
    L.NAMES_SLOW_LINE,
    true,
    true,
    true,
    true,
    true,
    true,
    false,
    "",
    true,
    true,
    true,
    true,
    true,
    true,
    true,
  ]);

  // Item 17: "Use a LEZ wallet folder" in SignerNeeded opens Settings on the wallet-folder panel
  // with the path field focused (same helper used by guide & settings links).
  const openWalletSettingsBlock = qml.slice(qml.indexOf("function openWalletFolderSettings("), qml.indexOf("function openWalletFolder("));
  check("Job V #17: 'Use a LEZ wallet folder' in detail opens Settings wallet-folder panel with path field focused", [
    signerNeededBlock.includes("onPressed: root.openWalletFolderSettings()"),
    openWalletSettingsBlock.includes("settingsWalletExpanded = true"),
    openWalletSettingsBlock.includes('tab = "settings"'),
    openWalletSettingsBlock.includes("Qt.callLater(root.focusSettingsWalletDir)"),
    openWalletSettingsBlock.includes("function focusSettingsWalletDir()"),
    openWalletSettingsBlock.includes("settingsWalletDir"),
    openWalletSettingsBlock.includes("forceActiveFocus()"),
    qml.includes('objectName: "vest.guideUseWalletFolderLink"'),
    qml.includes('objectName: "vest.settingsConnectUseWalletLink"'),
  ], [true, true, true, true, true, true, true, true, true]);

  // Item 18: Tab switch scrolls to the top and never auto-selects a schedule when no signer is connected.
  const schedA = { id: "AddrA111111111111111111111111111111111111111", address_base58: "AddrA111111111111111111111111111111111111111", read_only: true };
  const schedB = { id: "AddrB111111111111111111111111111111111111111", address_base58: "AddrB111111111111111111111111111111111111111", read_only: true };
  const onTabChangedBlock = qml.slice(qml.indexOf("onTabChanged: {"), qml.indexOf("function closeResult()"));
  const readChainTail = qml.slice(qml.indexOf("var keptSelected = Logic.findScheduleMatch"), qml.indexOf("Timer { id: listRetryTimer"));
  check("Job V #18: tab switch lands at top of page and never auto-selects a schedule without a signer", [
    L.resolveSelectedSchedule([schedA, schedB], [schedA, schedB], null, "", "", false),
    L.resolveSelectedSchedule([schedA, schedB], [schedA, schedB], "", "", "", false),
    L.resolveSelectedSchedule([schedA, schedB], [schedA, schedB], schedB.id, "", "", false)?.id,
    L.resolveSelectedSchedule([schedA, schedB], [schedA, schedB], null, "", "", true)?.id,
    onTabChangedBlock.includes("if (!autoTabSwitching)"),
    onTabChangedBlock.includes("page.contentY = 0"),
    onTabChangedBlock.includes("if (!hasSigner)"),
    onTabChangedBlock.includes("recipientId = null"),
    readChainTail.includes("(hasSigner && recipientSchedules.length) ? recipientSchedules[0].id : null"),
  ], [
    null,
    null,
    schedB.id,
    schedA.id,
    true,
    true,
    true,
    true,
    true,
  ]);

  // Item 19: Keep scroll anchored to open detail while scan inserts rows above it, and keep list
  // order stable across restarts using a single fixed sort key (claimable first, then number, then code).
  // 19a: Detail at y=110 (in viewport 0..720) shifts to y=3990 (+3880) -> anchors contentY to 3880.
  const shouldAnchorInView = L.shouldAnchorDetailScroll(150, 550, 0, 720, false);
  const anchoredAfterScan = L.anchoredScrollY(0, 3990 - 110, 720, 4600);
  // Detail off-screen below viewport (user clicked "Back to list" -> contentY=0 while detail is at 4040) -> no hijack.
  const shouldAnchorOffScreen = L.shouldAnchorDetailScroll(4040, 4440, 0, 720, false);
  // Sheet open even if partially scrolled -> still anchors.
  const shouldAnchorSheet = L.shouldAnchorDetailScroll(4040, 4440, 0, 720, true);

  // 19b: Stable sort across permutations (restarts) for both read-only and signed-in lists.
  const sClaim2 = { id: 2, chain_id: 2, address_base58: "B2222222222222222222222222222222222222222222", claimable: "50", claimed: "0", total: "100", mine: { beneficiary: true, creator: true } };
  const sClaim10 = { id: 10, chain_id: 10, address_base58: "A1111111111111111111111111111111111111111111", claimable: "50", claimed: "0", total: "100", mine: { beneficiary: true, creator: true } };
  const sUnvest1 = { id: 1, chain_id: 1, address_base58: "C3333333333333333333333333333333333333333333", claimable: "0", claimed: "0", total: "100", mine: { beneficiary: true, creator: true } };
  const sClosed0 = { id: 0, chain_id: 0, address_base58: "D4444444444444444444444444444444444444444444", claimable: "0", claimed: "100", total: "100", mine: { beneficiary: true, creator: true } };
  const roZ = { id: "Z9999999999999999999999999999999999999999999", address_base58: "Z9999999999999999999999999999999999999999999", read_only: true, claimable: "10", claimed: "0", total: "10" };
  const roA = { id: "A1111111111111111111111111111111111111111111", address_base58: "A1111111111111111111111111111111111111111111", read_only: true, claimable: "10", claimed: "0", total: "10" };
  const roM = { id: "M5555555555555555555555555555555555555555555", address_base58: "M5555555555555555555555555555555555555555555", read_only: true, claimable: "10", claimed: "0", total: "10" };
  const perm1 = L.visibleMySchedules([sClosed0, sClaim10, sUnvest1, sClaim2], true, true).map((s) => s.id);
  const perm2 = L.visibleMySchedules([sUnvest1, sClaim2, sClosed0, sClaim10], true, true).map((s) => s.id);
  const roPerm1 = L.visibleSchedules([roZ, roM, roA], "claimable", false, false).map((s) => s.id);
  const roPerm2 = L.visibleSchedules([roM, roA, roZ], "claimable", false, false).map((s) => s.id);
  const detailAnchorBlock = qml.slice(qml.indexOf("id: receiveDetailCard"), qml.indexOf('objectName: "vest.backToListLink"'));
  check("Job V #19: open detail scroll anchors when rows arrive above it and schedule lists sort deterministically across restarts", [
    shouldAnchorInView,
    anchoredAfterScan,
    shouldAnchorOffScreen,
    shouldAnchorSheet,
    perm1,
    perm2,
    roPerm1,
    roPerm2,
    detailAnchorBlock.includes("Logic.shouldAnchorDetailScroll("),
    detailAnchorBlock.includes("function resetAnchor()"),
    detailAnchorBlock.includes("function syncAnchor()"),
    detailAnchorBlock.includes("function flushDetailAnchor()"),
    onTabChangedBlock.includes("receiveDetailCard.resetAnchor()"),
  ], [
    true,
    3880,
    false,
    true,
    [2, 10, 1, 0],
    [2, 10, 1, 0],
    [roA.id, roM.id, roZ.id],
    [roA.id, roM.id, roZ.id],
    true,
    true,
    true,
    true,
    true,
  ]);
}

// ── Items A–D (Basecamp 0.4.2 live round fixes) ────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const actionQml = readFileSync(new URL("./qml/kit/Action.qml", import.meta.url), "utf8");
  const changesMd = readFileSync(new URL("../CHANGES-0.11.0.md", import.meta.url), "utf8");

  // Item A1: Names Wallet sent-but-not-final claim survives restart (4 of 6 blocks) and never
  // shows "Fully claimed." or sits under Finished until 6 blocks deep.
  const ADDR_A = "5xSHYZ1111111111111111111111111111111111Fpfu";
  const TX_A = "9a8b7c0123456789abcdef0123456789abcdef0123456789abcdef0123451234";
  const schedClaimedOnChain = L.fromModule({
    id: 42,
    chain_id: 785,
    address: "aa".repeat(32),
    address_base58: ADDR_A,
    creator: "11".repeat(32),
    beneficiary: "22".repeat(32),
    total: "100",
    claimed: "100",
    claimable: "0",
    locked: "0",
    kind: { type: "linear", start: 0, end: 10 },
    mine: { beneficiary: true, creator: false, cancel_authority: false, milestone_authority: false },
  });
  const savedFinalityRaw = L.serializePendingNamesAction({
    kind: "claim",
    scheduleId: "42",
    scheduleAddress: ADDR_A,
    at: "claim",
    tx: TX_A,
    includedBlock: 17053,
    confirmations: 4,
    finalityDepth: 6,
    startedAt: 1700000000000,
    amountDisplay: "100 LEZ",
    allClaimed: true,
    nextWaiting: "Vest keeps checking until the transaction is final (6 blocks).",
  });
  const parsedFinality = L.parsePendingNamesRequest(savedFinalityRaw);
  const restoredPa = L.pendingActionFromSaved(parsedFinality);
  const restoredState = { pendingAction: restoredPa };
  const waitingOnlyPa = L.pendingActionFromSaved(L.parsePendingNamesRequest(L.serializePendingNamesAction({
    kind: "claim",
    scheduleId: "42",
    scheduleAddress: ADDR_A,
    at: "claim",
    tx: TX_A,
    includedBlock: 0,
    confirmations: 0,
    finalityDepth: 6,
    startedAt: 1700000000000,
  })));
  check("Item A1: Names Wallet sent-but-not-final tx survives restart at 4 of 6 and stays under Claimable until final", [
    parsedFinality !== null && parsedFinality.phase === "finality" && parsedFinality.tx === TX_A,
    restoredPa.includedBlock,
    restoredPa.confirmations,
    restoredPa.finalityDepth,
    L.receiveCategory(schedClaimedOnChain, restoredState),
    L.visibleSchedules([schedClaimedOnChain], "claimable", true, true, restoredState).length,
    L.visibleSchedules([schedClaimedOnChain], "closed", true, true, restoredState).length,
    L.rowState(schedClaimedOnChain, restoredState),
    L.statusLine(schedClaimedOnChain, restoredState),
    // Matches by scheduleAddress even if local id changed across restart:
    L.receiveCategory({ ...schedClaimedOnChain, id: 99 }, restoredState),
    L.rowState({ ...schedClaimedOnChain, id: 99 }, restoredState),
    // Waiting-without-inclusion also survives restart and stays out of Finished:
    L.receiveCategory(schedClaimedOnChain, { pendingAction: waitingOnlyPa }),
    L.rowState(schedClaimedOnChain, { pendingAction: waitingOnlyPa }),
    L.namesPendingStatusLine(waitingOnlyPa).startsWith("Sent · transaction 9a8b7c…1234 · waiting"),
    // Main.qml persists and resumes finality state:
    qml.includes("function savePendingNamesAction("),
    qml.includes('if (saved.phase === "finality" && saved.tx !== "")'),
  ], [
    true,
    17053,
    4,
    6,
    "claimable",
    1,
    0,
    "Included in block 17,053 (not final yet · 4 of 6 blocks)",
    "Included in block 17,053 (not final yet · 4 of 6 blocks).",
    "claimable",
    "Included in block 17,053 (not final yet · 4 of 6 blocks)",
    "claimable",
    "claim sent, waiting for the network",
    true,
    true,
    true,
  ]);

  // Item A2: Fallback when saved record is missing: chain state unchanged < 6 blocks stays out of Finished.
  const chainUnconfirmed = {
    ...schedClaimedOnChain,
    claimed_block: 17053,
    chain_tip: 17057,
    claim_confirmations: 4,
    claim_finality_depth: 6,
    claim_not_final: true,
  };
  const chainFinalized = {
    ...schedClaimedOnChain,
    claimed_block: 17053,
    chain_tip: 17059,
    claim_confirmations: 6,
    claim_finality_depth: 6,
    claim_not_final: false,
  };
  check("Item A2: missing-record fallback keeps claimed schedule out of Finished until chain state is 6 blocks deep", [
    L.claimChainUnconfirmed(chainUnconfirmed),
    L.receiveCategory(chainUnconfirmed, null),
    L.visibleSchedules([chainUnconfirmed], "claimable", true, true, null).length,
    L.visibleSchedules([chainUnconfirmed], "closed", true, true, null).length,
    L.rowState(chainUnconfirmed, null),
    L.statusLine(chainUnconfirmed, null),
    L.claimChainUnconfirmed(chainFinalized),
    L.receiveCategory(chainFinalized, null),
    L.visibleSchedules([chainFinalized], "closed", true, true, null).length,
    L.rowState(chainFinalized, null),
    L.statusLine(chainFinalized, null),
  ], [
    true,
    "claimable",
    1,
    0,
    "Included in block 17,053 (not final yet · 4 of 6 blocks)",
    "Included in block 17,053 (not final yet · 4 of 6 blocks).",
    false,
    "closed",
    1,
    "Fully claimed",
    "Fully claimed.",
  ]);

  // Item B: On-chain schedule id shown everywhere, identical across different signers with different
  // local ids; never shows local id when chain_id is unknown; internal scheduleArg keeps local id.
  const ADDR_B1 = "5xSHYZ1111111111111111111111111111111111Fpfu";
  const ADDR_B2 = "8yTJZA2222222222222222222222222222222222Gqgv";
  const signer1Row = L.fromModule({
    id: 0,
    chain_id: 536,
    address_base58: ADDR_B1,
    creator: HEXID,
    beneficiary: "22".repeat(32),
    kind: { type: "linear", start: NOW + DAY, end: NOW + 10 * DAY },
    total: "1000",
    total_display: "1,000 LEZ",
    locked: "500",
    locked_display: "500 LEZ",
    claimed: "0",
    claimable: "0",
    mine: { beneficiary: true, creator: true, cancel_authority: true },
  });
  const signer2Row = L.fromModule({
    id: 129,
    chain_id: 536,
    address_base58: ADDR_B1,
    creator: HEXID,
    beneficiary: "22".repeat(32),
    kind: { type: "linear", start: NOW + DAY, end: NOW + 10 * DAY },
    total: "1000",
    total_display: "1,000 LEZ",
    locked: "500",
    locked_display: "500 LEZ",
    claimed: "0",
    claimable: "0",
    mine: { beneficiary: true, creator: true, cancel_authority: true },
  });
  const unknownChainIdRow = L.fromModule({
    id: 129,
    address_base58: ADDR_B2,
    creator: HEXID,
    beneficiary: "22".repeat(32),
    kind: { type: "linear", start: NOW + DAY, end: NOW + 10 * DAY },
    total: "1000",
    total_display: "1,000 LEZ",
    locked: "500",
    locked_display: "500 LEZ",
    claimed: "0",
    claimable: "0",
    mine: { beneficiary: true, creator: true, cancel_authority: true },
  });
  check("Item B: two signers with different local ids show the exact same on-chain id everywhere; unknown shows short code only", [
    L.scheduleNumber(signer1Row),
    L.scheduleNumber(signer2Row),
    L.scheduleHeading(signer1Row) === L.scheduleHeading(signer2Row),
    L.scheduleHeading(signer1Row),
    L.scheduleTitle(signer1Row) === L.scheduleTitle(signer2Row),
    L.scheduleTitle(signer1Row),
    L.unvestedRow(signer1Row, NAMES, NOW).label === L.unvestedRow(signer2Row, NAMES, NOW).label,
    L.confirmText("cancel", signer1Row, NAMES) === L.confirmText("cancel", signer2Row, NAMES),
    L.confirmText("cancel", signer1Row, NAMES).startsWith("Cancel schedule 536 (5xSHYZ…Fpfu)?"),
    L.walletActionSheet("cancel", { schedule: signer1Row }, NAMES).title === L.walletActionSheet("cancel", { schedule: signer2Row }, NAMES).title,
    L.walletActionSheet("cancel", { schedule: signer1Row }, NAMES).title,
    L.importResultLine({ ok: true, id: 129, chain_id: 785, address_base58: ADDR_B1 }, null, ADDR_B1, true),
    L.newLine([{ id: 129, chain_id: 785, address_base58: ADDR_B1, creator: HEXID }], NAMES),
    // Unknown chain_id: never leaks local id 129!
    L.scheduleNumber(unknownChainIdRow),
    L.scheduleHeading(unknownChainIdRow),
    L.scheduleTitle(unknownChainIdRow),
    L.confirmText("cancel", unknownChainIdRow, NAMES).includes("129"),
    L.importResultLine({ ok: true, id: 129, address_base58: ADDR_B2 }, null, ADDR_B2, true),
    // Internal calls still use local id:
    L.scheduleArg(signer1Row),
    L.scheduleArg(signer2Row),
  ], [
    536,
    536,
    true,
    "Schedule 536 · 5xSHYZ…Fpfu",
    true,
    "Schedule 536 · 5xSHYZ…Fpfu · evenly · 1,000 LEZ",
    true,
    true,
    true,
    true,
    "Cancel schedule 536 · 5xSHYZ…Fpfu?",
    "Added schedule 785 · 5xSHYZ…Fpfu.",
    "New: schedule 785 · 5xSHYZ…Fpfu from alice",
    "",
    "Schedule 8yTJZA…Gqgv",
    "Schedule 8yTJZA…Gqgv · evenly · 1,000 LEZ",
    false,
    "Added schedule 8yTJZA…Gqgv.",
    "0",
    "129",
  ]);

  // Item C: (1) Refused presses while a send is pending explain why where pressed;
  // (2) After 3 minutes without inclusion, "Stop waiting here" unlocks Vest while keeping the record
  // and blocking duplicate same-action sends until the tx lands or its nonce is used.
  const T_SENT = 1700000000000;
  const stuckWalletJob = { job: "ws-9", kind: "claim", scheduleId: "42", txHash: TX_A, startedAt: T_SENT, submittedAt: T_SENT, includedBlock: 0 };
  const includedWalletJob = { ...stuckWalletJob, includedBlock: 17053 };
  const stuckNamesPa = { kind: "claim", scheduleId: "42", scheduleAddress: ADDR_A, tx: TX_A, startedAt: T_SENT, submittedAt: T_SENT, includedBlock: 0 };
  const detachedList = [{ job: "ws-9", kind: "claim", scheduleId: "42", scheduleAddress: ADDR_A, txHash: TX_A, detached: true }];
  check("Item C: refused presses explain why, and Stop waiting here appears at 3 min without inclusion and blocks double-sends", [
    L.STOP_WAITING_AFTER_MS,
    L.canStopWaiting(stuckWalletJob, T_SENT + 179999),
    L.canStopWaiting(stuckWalletJob, T_SENT + 180000),
    L.canStopWaiting(includedWalletJob, T_SENT + 600000),
    L.canStopWaiting(stuckNamesPa, T_SENT + 179999),
    L.canStopWaiting(stuckNamesPa, T_SENT + 180000),
    L.canStopWaiting({ job: "ws-1", kind: "claim", txHash: "", startedAt: T_SENT }, T_SENT + 600000),
    L.pendingSendRefusal({ walletSendJob: stuckWalletJob }).includes("still being sent"),
    L.pendingSendRefusal({ pendingAction: stuckNamesPa }).includes("still being sent"),
    L.pendingSendRefusal({}),
    // Same action on same schedule stays blocked while detached; different schedule or action allowed:
    L.isActionBlockedByDetached(detachedList, "claim", "42", ADDR_A),
    L.isActionBlockedByDetached(detachedList, "claim_private", "42", ADDR_A),
    L.isActionBlockedByDetached(detachedList, "claim", "99", ADDR_B2),
    L.isActionBlockedByDetached(detachedList, "cancel", "42", ADDR_A),
    // Detached claim still keeps schedule out of Finished if it lands before finality:
    L.receiveCategory(schedClaimedOnChain, { detachedSends: detachedList }),
    // Action.qml + Main.qml wiring for refusal feedback & Stop waiting here:
    actionQml.includes("property bool notifyBlocked: false") && actionQml.includes("signal blockedPressed()"),
    qml.includes('onBlockedPressed: root.showBlockedReason("create", "")'),
    qml.includes('onBlockedPressed: root.showBlockedReason("import", "")'),
    qml.includes('onBlockedPressed: root.showBlockedReason("claim",'),
    qml.includes('onBlockedPressed: root.showBlockedReason("transfer",'),
    qml.includes('onBlockedPressed: root.showBlockedReason("manage",'),
    qml.includes('text: "Stop waiting here"'),
    qml.includes("root.detachCurrentSend(") && qml.includes("root.detachPendingAction()"),
    qml.includes("Logic.STOP_WAITING_NOTE"),
  ], [
    180000,
    false,
    true,
    true,
    false,
    true,
    false,
    true,
    true,
    "",
    true,
    true,
    false,
    false,
    "claimable",
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
    true,
  ]);

  // Item D: pastStartWarning exact wording and CHANGES-0.11.0.md entries.
  check("Item D: pastStartWarning wording and CHANGES-0.11.0.md fixes + known limits", [
    L.pastStartWarning("linear", NOW - 1000, NOW),
    L.pastStartWarning("cliff-linear", NOW - 1000, NOW),
    changesMd.includes("LEZ create and cancel confirmation sheets show no fee line yet"),
    changesMd.includes("A start date in the past keeps its date"),
    changesMd.includes("Stop waiting here"),
    changesMd.includes("Consistent on-chain schedule numbers across signers"),
    changesMd.includes("across Names Wallet restarts"),
  ], [
    "That start date is in the past: the part already unlocked can be claimed at once.",
    "That start date is in the past: the part already unlocked can be claimed at once.",
    true,
    true,
    true,
    true,
    true,
  ]);
}

// ── Job Z: 0.11.1 live round fixes ──────────────────────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const actionQml = readFileSync(new URL("./qml/kit/Action.qml", import.meta.url), "utf8");

  // Z1a: Restore at 1 of 6 -> tip advances -> reaches 6 -> final and unlocked.
  // Z1b: Restore with Names Wallet NOT connected (hasSigner = false, chainOpen = true) -> still polls & advances.
  // Z1c: Un-done block -> returns to "Sent · waiting…".
  // Z1d: Live "k of 6" count follows scan tip (never "0 of 6" at depth 2; caps display at 5 of 6 until verified final).
  // Z1e: "Stop waiting here" offered after 3 minutes for included-but-not-final AND stalled records.
  const ADDR_Z = "ZoejwV1111111111111111111111111111111111EQVw";
  const TX_Z = "7f6e5d0123456789abcdef0123456789abcdef0123456789abcdef012345abcd";
  const T0 = 1700000000000;
  const schedZ = L.fromModule({
    id: 42,
    chain_id: 791,
    address: "aa".repeat(32),
    address_base58: ADDR_Z,
    creator: "11".repeat(32),
    beneficiary: "22".repeat(32),
    total: "100",
    claimed: "100",
    claimable: "0",
    locked: "0",
    kind: { type: "linear", start: 0, end: 10 },
    mine: { beneficiary: true, creator: false, cancel_authority: false, milestone_authority: false },
  });
  const savedAt1Of6 = L.serializePendingNamesAction({
    kind: "claim",
    scheduleId: "42",
    scheduleAddress: ADDR_Z,
    at: "claim",
    tx: TX_Z,
    includedBlock: 17670,
    confirmations: 1,
    finalityDepth: 6,
    startedAt: T0,
    submittedAt: T0,
    includedAt: T0 + 10000,
    lastAdvancedAt: T0 + 10000,
    amountDisplay: "100 LEZ",
    allClaimed: true,
    nextWaiting: "Vest keeps checking until the transaction is final (6 blocks).",
  });

  // Restore on startup (even BEFORE Names Wallet connects: hasSigner=false, chainOpen=true):
  const restored = L.parseResumablePendingFinality(savedAt1Of6, null, []);
  const pollsWithoutNames = L.shouldPollPendingAction(restored, true, false, false);
  const blockedWhileChainClosed = L.shouldPollPendingAction(restored, false, false, false);
  const noDuplicateWhenInFlight = L.shouldPollPendingAction(restored, true, true, true);
  // While restored at 1 of 6, schedule is locked & stays in Claimable:
  const lockedBeforeFinal = L.pendingSendRefusal({ pendingAction: restored }) !== "";
  // Tip advances to 17673 (depth 3):
  const step3 = L.applyPendingTxPoll(restored, { ok: true, state: "included", included_block: 17670, tip: 17673, confirmations: 3, finality_depth: 6, final: false }, T0 + 40000, 17673);
  // Tip advances to 17676 (depth 6) -> final & unlocked!
  const step6 = L.applyPendingTxPoll(step3.next, { ok: true, state: "final", included_block: 17670, tip: 17676, confirmations: 6, finality_depth: 6, final: true }, T0 + 70000, 17676);
  const unlockedAfterFinal = L.pendingSendRefusal({ pendingAction: step6.next }) === "";
  const statusAfterFinal = L.statusLine(schedZ, { pendingAction: step6.next });
  const catAfterFinal = L.receiveCategory(schedZ, { pendingAction: step6.next });

  // Un-done block (reorg): poll returns state "pending" -> back to "Sent · waiting…":
  const stepReorg = L.applyPendingTxPoll(step3.next, { ok: true, state: "pending", included_block: null, confirmations: 0, finality_depth: 6, final: false }, T0 + 50000, 17673);

  // Live "k of 6" follows scan tip: confirmations=0 from earlier poll while scan tip is 17672 (depth 2) -> shows "2 of 6":
  const paAt0 = Object.assign({}, restored, { confirmations: 0 });
  const liveConfAtDepth2 = L.effectiveConfirmations(17670, 0, 6, 17672);
  const liveConfCappedBeforeFinal = L.effectiveConfirmations(17670, 1, 6, 17676);
  const liveNamesLineAtDepth2 = L.namesPendingStatusLine(paAt0, 17672);
  const liveWalletLineAtDepth2 = L.walletSendingLine(T0, T0 + 20000, "", "", TX_Z, 17670, 0, 6, 17672);
  const liveRowStateAtDepth2 = L.rowState(schedZ, { pendingAction: paAt0, scanTip: 17672 });

  // Stop waiting here after 3 minutes for included-but-not-final & stalled records:
  const stopBefore3m = L.canStopWaiting(restored, T0 + 10000 + 179999);
  const stopAt3mIncluded = L.canStopWaiting(restored, T0 + 10000 + 180000);
  const stepTransient = L.applyPendingTxPoll(restored, { ok: true, state: "unknown", finality_depth: 6, final: false }, T0 + 200000, 17671);
  const stopAfterStalled = L.canStopWaiting(stepTransient.next, T0 + 10000 + 180000);

  const pollBlockZ = qml.slice(qml.indexOf("function pollPendingAction()"), qml.indexOf("Timer { id: pendingPollTimer"));
  const chainOpenBlockZ = qml.slice(qml.indexOf("onChainOpenChanged:"), qml.indexOf("// ── Signer seam:"));
  const discoverBlockZ = qml.slice(qml.indexOf("function discoverOnce()"), qml.indexOf("Timer {\n        id: scanTimer"));
  check("Job Z #1: restored 1-of-6 claim keeps polling without Names Wallet, tracks scan tip, handles reorg, and offers Stop waiting after 3 min", [
    restored !== null && restored.includedBlock === 17670 && restored.confirmations === 1,
    pollsWithoutNames,
    blockedWhileChainClosed,
    noDuplicateWhenInFlight,
    lockedBeforeFinal,
    step3.action,
    step3.next.confirmations,
    step3.next.tries,
    step3.statusLine,
    step6.action,
    step6.next,
    step6.keepPolling,
    unlockedAfterFinal,
    statusAfterFinal,
    catAfterFinal,
    stepReorg.action,
    stepReorg.outcome.reorged,
    stepReorg.next.includedBlock,
    stepReorg.statusLine.startsWith("Sent · transaction 7f6e5d…abcd · waiting"),
    stepReorg.keepPolling,
    liveConfAtDepth2,
    liveConfCappedBeforeFinal,
    liveNamesLineAtDepth2,
    liveWalletLineAtDepth2.includes("2 of 6 blocks"),
    liveRowStateAtDepth2,
    stopBefore3m,
    stopAt3mIncluded,
    stepTransient.action,
    stopAfterStalled,
    // Main.qml wiring checks:
    chainOpenBlockZ.includes("maybeResumePendingFinality()") && chainOpenBlockZ.includes("kickPendingPoll()"),
    pollBlockZ.includes("if (!chainOpen)") && !pollBlockZ.slice(0, pollBlockZ.indexOf("if (pendingAction.tx)")).includes("!connected"),
    discoverBlockZ.includes("kickPendingPoll()"),
    qml.includes('objectName: "vest.namesPendingCard"'),
  ], [
    true,
    true,
    false,
    false,
    true,
    "included",
    3,
    1,
    "Included in block 17,670 (not final yet · 3 of 6 blocks) · transaction 7f6e5d…abcd.",
    "final",
    null,
    false,
    true,
    "Fully claimed.",
    "closed",
    "pending",
    true,
    0,
    true,
    true,
    2,
    5,
    "Included in block 17,670 (not final yet · 2 of 6 blocks) · transaction 7f6e5d…abcd.",
    true,
    "Included in block 17,670 (not final yet · 2 of 6 blocks)",
    false,
    true,
    "unknown",
    true,
    true,
    true,
    true,
    true,
  ]);

  // Z2: Schedule numbers everywhere: Technical details, cancel sheet, New banner, and identical
  // across wallet-folder, Names Wallet, and read-only (no signer) rows.
  const ADDR_Z2 = "4Ld6dd1111111111111111111111111111111111LyKj";
  const baseZ2 = {
    chain_id: 791,
    address: "bb".repeat(32),
    address_base58: ADDR_Z2,
    creator: HEXID,
    beneficiary: "22".repeat(32),
    total: "500",
    total_display: "500 LEZ",
    locked: "500",
    locked_display: "500 LEZ",
    claimed: "0",
    claimable: "0",
    kind: { type: "linear", start: NOW + DAY, end: NOW + 10 * DAY },
    mine: { beneficiary: true, creator: true, cancel_authority: true },
  };
  const walletRowZ2 = L.fromModule({ ...baseZ2, id: 12 });
  const namesRowZ2 = L.fromModule({ ...baseZ2, id: 88 });
  const readOnlyRowZ2 = L.normalizeRowForSigner({ ...baseZ2, id: ADDR_Z2, read_only: true }, false);
  const techBlockZ = qml.slice(qml.indexOf("TechDetails {"), qml.indexOf("// ── Pay out"));
  check("Job Z #2: schedule number shown consistently in Technical details, cancel sheet, New banner, and across all signer modes", [
    L.scheduleHeading(walletRowZ2),
    L.scheduleHeading(namesRowZ2),
    L.scheduleHeading(readOnlyRowZ2),
    L.walletActionSheet("cancel", { schedule: walletRowZ2 }, NAMES).title,
    L.confirmText("cancel", namesRowZ2, NAMES).startsWith("Cancel schedule 791 (4Ld6dd…LyKj)?"),
    L.newLine([{ id: 88, chain_id: 791, address_base58: ADDR_Z2, creator: HEXID }], NAMES),
    techBlockZ.includes("summary: root.selected ? Logic.scheduleHeading(root.selected) : \"\""),
    techBlockZ.includes('key: "Schedule number"'),
  ], [
    "Schedule 791 · 4Ld6dd…LyKj",
    "Schedule 791 · 4Ld6dd…LyKj",
    "Schedule 791 · 4Ld6dd…LyKj",
    "Cancel schedule 791 · 4Ld6dd…LyKj?",
    true,
    "New: schedule 791 · 4Ld6dd…LyKj from alice",
    true,
    true,
  ]);

  // Z3: Claim button disabled AND looks disabled while "Estimating the fee…".
  const confirmEstimating = L.walletPublicConfirmBeforeFee(
    { id: 1, token: "00".repeat(32), beneficiary: "22".repeat(32), claimable: "100", claimable_display: "100 LEZ", total: "100", claimed: "0" },
    { claimable: "100", claimable_display: "100 LEZ" },
    {}
  );
  const confirmReady = L.walletPublicConfirmAfterFee(
    confirmEstimating,
    { ok: true, summary: { claimable: "100", claimable_display: "100 LEZ", estimated_fee: "1000", estimated_fee_display: "1,000 LEZ", fee_simulated: true, fee_covered: true } },
    0,
    "22".repeat(32)
  );
  const confirmBtnBlock = qml.slice(qml.indexOf('objectName: "vest.confirmClaimButton"'), qml.indexOf('objectName: "vest.recheckPrivateClaimButton"'));
  check("Job Z #3: Claim button looks disabled in exact lockstep with being disabled during 'Estimating the fee…'", [
    confirmEstimating.feeText,
    confirmEstimating.checkingFee,
    L.confirmClaimButtonEnabled(confirmEstimating, null, null, null),
    confirmReady.checkingFee,
    L.confirmClaimButtonEnabled(confirmReady, null, null, null),
    confirmBtnBlock.includes("enabledNow: Logic.confirmClaimButtonEnabled("),
    confirmBtnBlock.includes("enabled: Logic.confirmClaimButtonEnabled("),
    actionQml.includes("color: !action.live ? look.dim : (action.strong ? look.slate : look.ink)"),
  ], [
    "Estimating the fee…",
    true,
    false,
    false,
    true,
    true,
    true,
    true,
  ]);
}

// ── Vest 0.11.3: #1 Names Wallet failure / cancel feedback ───────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const privReason = "Names can't make the proof a private change needs on this computer: RISC0_PROVER=local asks for it inside names, and this names was built without that (the local-prove feature). Unset RISC0_PROVER to use r0vm, then try again. Nothing was sent.";
  const privFail = L.namesRequestResult({ state: "failed", kind: "private_call", error: privReason }, "the private claim");
  const pubFail = L.namesRequestResult({ state: "failed", kind: "call", error: "The network refused the claim: nonce mismatch. Nothing was sent." }, "the claim");
  const refused = L.namesRequestResult({ state: "refused", error: "Names Wallet refused this claim. Nothing was sent." }, "the private claim");
  const rejectedWithReason = L.namesRequestResult({ state: "rejected", error: "Names Wallet refused: prover missing. Nothing was sent." }, "the private claim");
  const cancelled = L.namesRequestResult({ state: "cancelled" }, "the private claim");
  const declined = L.namesRequestResult({ state: "rejected" }, "the claim");

  check("Vest 0.11.3 #1: failed private claim shows red trimmed reason with 'Nothing was sent.' and stays kept", [
    privFail.bad,
    privFail.muted,
    privFail.keep,
    privFail.line.startsWith("Names can't make the proof a private change needs on this computer:"),
    privFail.line.endsWith("… Nothing was sent."),
    privFail.line.length <= 136,
    !privFail.line.includes(".."),
  ], [true, false, true, true, true, true, true]);

  check("Vest 0.11.3 #1: failed public claim and refused requests show red reason and stay kept", [
    pubFail.bad,
    pubFail.muted,
    pubFail.keep,
    pubFail.line,
    refused.bad,
    refused.keep,
    refused.line,
    rejectedWithReason.bad,
    rejectedWithReason.keep,
    rejectedWithReason.line,
  ], [
    true,
    false,
    true,
    "Names Wallet couldn't send the claim: The network refused the claim: nonce mismatch. Nothing was sent.",
    true,
    true,
    "Names Wallet refused this claim. Nothing was sent.",
    true,
    true,
    "Names Wallet refused: prover missing. Nothing was sent.",
  ]);

  check("Vest 0.11.3 #1: cancelled or declined in Names Wallet shows plain grey line", [
    cancelled.bad,
    cancelled.muted,
    cancelled.keep,
    cancelled.line,
    declined.bad,
    declined.muted,
    declined.keep,
    declined.line,
  ], [
    false,
    true,
    false,
    "Cancelled in Names Wallet. Nothing was sent.",
    false,
    true,
    false,
    "Cancelled in Names Wallet. Nothing was sent.",
  ]);

  const refreshBlock = qml.slice(qml.indexOf("function refresh("), qml.indexOf("function readChain("));
  const privDoneBlock = qml.slice(qml.indexOf("function privateClaimHandlers("), qml.indexOf("function handlePrivateUpdate("));
  const pubDoneBlock = qml.slice(qml.indexOf("function confirmClaim()"), qml.indexOf("function cancelClaim()"));
  check("Vest 0.11.3 #1: Main.qml preserves failure result across post-failure refresh(true) and styles muted grey", [
    refreshBlock.includes("if (resultBad && !keepResult) say(\"\")"),
    privDoneBlock.includes("Logic.namesRequestResult(v, \"the private claim\")"),
    privDoneBlock.includes("root.refresh(true)"),
    pubDoneBlock.includes("Logic.namesRequestResult(v, \"the claim\")"),
    pubDoneBlock.includes("root.refresh(true)"),
    qml.includes("property bool resultMuted: false"),
    qml.includes("color: root.resultBad ? root.look.alarm : (root.resultMuted ? root.look.dim : root.look.ink)"),
  ], [true, true, true, true, true, true, true]);
}

// ── Vest 0.11.3: #2 Read-only view (no signer) ───────────────────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const roLive = L.fromModule({
    id: "ro1", claimable: "2", claimed: "0", total: "2", claimable_display: "2 LEZ",
    cancelled: false, mine: { beneficiary: false }, read_only: true
  });
  const roCancelled = L.fromModule({
    id: "ro2", claimable: "5", claimed: "0", total: "10", claimable_display: "5 LEZ",
    cancelled: true, mine: { beneficiary: false }, read_only: true
  });
  const signedMine = L.fromModule({
    id: 1, claimable: "2", claimed: "0", total: "2", claimable_display: "2 LEZ",
    cancelled: false, mine: { beneficiary: true }
  });
  const choiceBlock = qml.slice(qml.indexOf("component Choice: Rectangle"), qml.indexOf("component ChoiceInline"));

  check("Vest 0.11.3 #2: read-only mode uses neutral heading, note, 'unlocked', hidden badges, and non-selectable rows", [
    L.claimableHeading(false),
    L.claimableHeading(true),
    L.claimableEmptyHeading(false),
    L.claimableEmptyHeading(true),
    L.READ_ONLY_CLAIMABLE_NOTE,
    L.rowState(roLive, null, false),
    L.rowState(roCancelled, null, false),
    L.rowState(signedMine, null, true),
    L.rowState(signedMine, null),
    L.visibleMenuItems([roLive, roCancelled], false).every((m) => m.count === -1),
    L.visibleMenuItems([signedMine], true)[0].count,
    qml.includes("Logic.claimableHeading(root.hasSigner)"),
    qml.includes('objectName: "vest.readOnlyClaimableNote"'),
    qml.includes("selectable: root.hasSigner"),
    choiceBlock.includes("property bool selectable: true"),
    choiceBlock.includes("visible: choice.selectable"),
  ], [
    "Schedules on the network",
    "Ready to claim",
    "No unlocked schedules on the network",
    "Nothing to claim right now",
    "Connect Names Wallet to see the ones paying you.",
    "2 LEZ unlocked",
    "Cancelled · 5 LEZ unlocked",
    "2 LEZ to claim",
    "2 LEZ to claim",
    true,
    1,
    true,
    true,
    true,
    true,
    true,
  ]);
}

// ── Vest 0.11.3: #3 Amounts: no long decimals (exact BigInt-free string arithmetic) ──────
{
  const logicSrc = readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8");
  const E18 = "1000000000000000000";
  const fiveTkna = "5" + E18.slice(1);
  // 5 TKNA evenly over 1,200,000 ms, read at t = 785,767 ms -> exact repeating fraction 3.274029166666666666...
  const tknaSched = {
    kind: "linear",
    start: 0,
    end: 1200000,
    total: fiveTkna,
    claimed: "0",
    token: "04".repeat(32),
    symbol: "TKNA",
    token_name: "TKNA",
    decimals: 18,
  };
  const exactVestedStr = L.mulDivFloorString(fiveTkna, "785767", "1200000");
  const exactThirdStr = L.mulDivFloorString(fiveTkna, "1", "3");
  // Screenshot b10-vest-read.png case: 5 TKNA with 1.725970833333333333 claimed -> 3.274029166666666667 remaining.
  const b10Row = L.fromModule({
    id: "DkCka911111111111111111111111111111111111CTXQ",
    address_base58: "DkCka911111111111111111111111111111111111CTXQ",
    kind: { type: "linear", start: 0, end: 1200000 },
    token: "04".repeat(32),
    token_name: "TKNA",
    symbol: "TKNA",
    decimals: 18,
    total: fiveTkna,
    total_display: "5 TKNA",
    claimed: "1725970833333333333",
    claimed_display: "1.725970833333333333 TKNA",
    claimable: "3274029166666666667",
    claimable_display: "3.274029166666666667 TKNA",
    locked: "0",
    locked_display: "0 TKNA",
    mine: { beneficiary: false },
    read_only: true,
  });

  check("Vest 0.11.3 #3: 5 TKNA evenly at repeating-fraction time uses exact BigInt-free string math and caps long decimals", [
    exactVestedStr,
    L.vested(tknaSched, 785767),
    L.claimable(tknaSched, 785767),
    L.fromBaseDisplay(exactVestedStr, 18),
    L.formatDisplayAmount(exactVestedStr, tknaSched),
    exactThirdStr,
    L.formatDisplayAmount(exactThirdStr, tknaSched),
    b10Row.claimable_display,
    b10Row.claimed_display,
    L.rowState(b10Row, null, false),
    L.rowState(b10Row, null, true),
  ], [
    "3274029166666666666",
    "3274029166666666666",
    "3274029166666666666",
    "3.274029",
    "3.274029 TKNA",
    "1666666666666666666",
    "1.666666 TKNA",
    "3.274029 TKNA",
    "1.72597 TKNA",
    "3.274029 TKNA unlocked",
    "3.274029 TKNA to claim",
  ]);

  check("Vest 0.11.3 #3: respects token decimals, whole units for LEZ/no-decimals, trims trailing zeros, handles tiny non-zero, and has no BigInt literal", [
    L.formatDisplayAmount("5000000000000000000", { symbol: "TKNA", decimals: 18 }),
    L.formatDisplayAmount("1500000000000000000", { symbol: "TKNA", decimals: 18 }),
    L.formatDisplayAmount("3274000000000000000", { symbol: "TKNA", decimals: 18 }),
    L.formatDisplayAmount("1", { symbol: "TKNA", decimals: 18 }),
    L.formatDisplayAmount("0", { symbol: "TKNA", decimals: 18 }),
    L.formatDisplayAmount("327", { symbol: "USDC", decimals: 2 }),
    L.formatDisplayAmount("320", { symbol: "USDC", decimals: 2 }),
    L.formatDisplayAmount("2", { token: "LEZ" }, 0),
    L.formatDisplayAmount("300", { name: "Names", decimals: 0 }),
    L.formatDisplayAmount("300", { name: "Acme" }),
    L.trimDisplayAmount("3.2740291666666667 TKNA", 18),
    L.trimDisplayAmount("3.2740291666666667 USDC", 2),
    L.trimDisplayAmount("3.2740291666666667 LEZ", 0),
    L.trimDisplayAmount("5.000000 TKNA", 18),
    /\b\d+n\b/.test(logicSrc),
  ], [
    "5 TKNA",
    "1.5 TKNA",
    "3.274 TKNA",
    "< 0.000001 TKNA",
    "0 TKNA",
    "3.27 USDC",
    "3.2 USDC",
    "2 LEZ",
    "300 Names",
    "300 base units of Acme",
    "3.274029 TKNA",
    "3.27 USDC",
    "3 LEZ",
    "5 TKNA",
    false,
  ]);
}

// ── A fee bigger than the claim, and the fee before Create ─────────────────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const renderPy = readFileSync(new URL("./tools/render.py", import.meta.url), "utf8");
  const OVER = "The fee is more than this claim: you'd pay about 473,368 LEZ to receive 161 LEZ.";
  const WAIT = " If you wait until more has unlocked, one fee covers a bigger claim.";
  const sum = (extra) => Object.assign({
    claimable: "161", claimable_display: "161 LEZ", is_token: false,
    estimated_fee: "473368", estimated_fee_display: "473,368 LEZ", fee_reserve: "590344", fee_needed: "590344",
    fee_simulated: true, fee_covered: true, fee_available: "29263768", fee_available_display: "29,263,768 LEZ",
  }, extra || {});
  const SHORT = { fee_covered: false, fee_available: "1000", fee_available_display: "1,000 LEZ", fee_needed_display: "590,344 LEZ", short_by: "589344", short_by_display: "589,344 LEZ" };
  const row = (extra) => Object.assign({ id: 1, token: "00".repeat(32), kind: "linear", total: "1000000", claimed: "0", claimable: "161", locked: "999839" }, extra || {});

  // Both public sheets: Names Wallet's and the wallet folder's.
  for (const [who, f] of [["Names Wallet", (x, left) => L.namesPublicFee(x, "alice", 0, left)], ["wallet folder", (x, left) => L.walletPublicFee(x, 0, left)]]) {
    const over = f(sum(), "1000000");
    check(who + ": a fee bigger than the LEZ claimed is said plainly and doesn't block", [over.status, over.ok, over.alarm],
      [OVER + WAIT + " You can still claim.", true, true]);
    check(who + ": what to do next depends on what will still unlock (what is left minus this claim)", [
      f(sum(), "161").status, f(sum(), "473368").status, f(sum(), "473367").status, f(sum(), "").status, f(sum()).status,
    ], [
      OVER + " Nothing more will unlock in this schedule. You can still claim.",
      OVER + WAIT + " You can still claim.",
      OVER + " Even everything left in this schedule (473,367 LEZ) is less than the fee. You can still claim.",
      OVER + " You can still claim.",
      OVER + " You can still claim.",
    ]);
    check(who + ": a token claim, a claim as big as the fee and an unknown fee are not compared", [
      sum({ is_token: true }), sum({ is_token: undefined }), sum({ claimable: "473368" }), sum({ claimable: "9007199254740993000" }),
      sum({ fee_simulated: false }), sum({ estimated_fee: "0" }), sum({ estimated_fee: null }),
    ].map(x => f(x, "1000000").status.includes("more than this claim")), [false, false, false, false, false, false, false]);
    check(who + ": a claim worth more than its fee still says ok", f(sum({ claimable: "473369" }), "473369").status.startsWith("Fee check: ok (holds 29,263,768 LEZ"), true);
    check(who + ": a short balance says both, the shortfall first", f(sum(SHORT), "161").status,
      "Not enough LEZ for the fee: add at least 589,344 LEZ (holds 1,000 LEZ; needs 590,344 LEZ), then Check claim again. " + OVER + " Nothing more will unlock in this schedule.");
    check(who + ": a refused claim says only why", f(sum({ revert_reason: "clock" }), "161").status, "The network would refuse this claim: clock. Nothing was sent.");
  }
  check("Exact past 2^53: one unit decides", [
    L.feeOverClaimLine("9007199254740993", "9007199254740992", false, "", 0) !== "", L.feeOverClaimLine("9007199254740992", "9007199254740993", false, "", 0),
  ], [true, ""]);

  // Private claims: Names Wallet's quote and the wallet folder's dry run.
  const quote = { fee_about: "5559904", available: "7567612", covered: true };
  const PRIV = "The fee is more than this claim: you'd pay about 5,559,904 LEZ to receive 161 LEZ.";
  const priv = L.privateFeeText(quote, 0, { amount: "161", isToken: false, left: "161" });
  check("Private claim through Names Wallet: the same warning, not blocked", [priv.status, priv.ok, priv.alarm],
    [PRIV + " Nothing more will unlock in this schedule. You can still claim.", true, true]);
  check("Private token claim through Names Wallet: ok as before", L.privateFeeText(quote, 0, { amount: "161", isToken: true, left: "161" }).status, "Fee check: ok (holds 7,567,612 LEZ)");

  // The open wallet-folder sheets keep the button live and show the warning in the alarm colour.
  const privSum = sum({ estimated_fee: "5559904", estimated_fee_display: "5,559,904 LEZ" });
  const pub = L.walletPublicConfirmAfterFee(L.walletPublicConfirmBeforeFee(row(), sum(), {}), { ok: true, summary: sum() }, 0);
  const prv = L.walletPrivateConfirmAfterFee(L.walletPrivateConfirmBeforeFee(row(), privSum, "Private/x"), { ok: true, summary: privSum }, 0, {});
  const fine = L.walletPublicConfirmAfterFee(L.walletPublicConfirmBeforeFee(row(), sum(), {}), { ok: true, summary: sum({ claimable: "900000" }) }, 0);
  check("Wallet folder sheets: warned, in the alarm colour, and still claimable", [
    pub.fee.message, pub.fee.alarm, L.confirmClaimButtonEnabled(pub, null, null, null),
    prv.fee.message, prv.fee.alarm, L.confirmClaimButtonEnabled(prv, null, null, null), fine.fee.alarm,
  ], [
    OVER + WAIT + " You can still claim.", true, true,
    PRIV + " Even everything left in this schedule (1,000,000 LEZ) is less than the fee. You can still claim.", true, true, false,
  ]);
  check("What is left in a schedule: total minus claimed; once cancelled only its claimable; unknown when the row doesn't say", [
    L.stillInSchedule(row()), L.stillInSchedule(row({ claimed: "52000" })), L.stillInSchedule(row({ cancelled: true, claimable: "43", locked: "347117" })),
    L.stillInSchedule(row({ total: undefined })), L.stillInSchedule(row({ claimed: "x" })), L.stillInSchedule(row({ claimed: "1000001" })), L.stillInSchedule(null),
    L.stillInSchedule(row({ total: "9007199254740993000", claimed: "1" })),
  ], ["1000000", "948000", "43", "", "", "", "", "9007199254740992999"]);

  // Create: words only, and Names Wallet is named only when it is the one asked.
  const createAt = qml.indexOf('objectName: "vest.createButton"');
  const noteAt = qml.indexOf('objectName: "vest.createFeeNote"');
  check("The network fee is said right above Create, without a figure where none is known", [
    L.createFeeNote("names"), L.createFeeNote("wallet"),
    noteAt > 0 && noteAt < createAt && createAt - noteAt < 1200,
    qml.includes("text: Logic.createFeeNote(root.activeSigner, root.lezFees, root.nativeDecimals)"),
    qml.includes('tokenFeeCheck.line : Logic.createFeeNote("wallet", root.lezFees, root.nativeDecimals)'),
  ], [
    "There is also a network fee, paid in LEZ on top of the amount. Names Wallet shows it before anything is sent.",
    "There is also a network fee, paid in LEZ on top of the amount.", true, true, true,
  ]);
  check("Both public sheets and the private one know what is left in the schedule; render.py covers the screens", [
    qml.split("left: Logic.stillInSchedule(s)").length - 1,
    ["claim-fee-over", "claim-fee-over-390", "claim-fee-under", "create-fee-note", "create-fee-note-390", "wallet-folder-create-sheet"].every(n => renderPy.includes('"' + n + '"')),
  ], [2, true]);
}

// ── Vest 0.11.5: fixes from the real create-and-claim journey (2026-12-24) ─────────────────
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const renderPy = readFileSync(new URL("./tools/render.py", import.meta.url), "utf8");
  // Bug 1: the list is read, a block or two pass (more unlocks), then Check claim reads the claim
  // again. The journey's figures: a 5,000 LEZ evenly schedule against a fee of 481,160.
  const FEE = "481160";
  const listRow = (claimed, claimable) => ({ id: 7, token: "00".repeat(32), kind: "linear", total: "5000", claimed, claimable,
    locked: String(5000 - Number(claimed) - Number(claimable)) });
  const fresh = (claimable) => ({ claimable, claimable_display: claimable + " LEZ", is_token: false, estimated_fee: FEE, estimated_fee_display: "481,160 LEZ",
    fee_reserve: "600000", fee_needed: "600000", fee_simulated: true, fee_covered: true, fee_available: "9038775", fee_available_display: "9,038,775 LEZ" });
  const everything = (n) => " Even everything left in this schedule (" + n + " LEZ) is less than the fee.";
  const cases = [
    // [list's claimed, list's claimable, claim read later, what is really left]
    ["0", "700", "755", "5,000"],      // before claim 1: 55 unlocked in between (the old line said 5,055)
    ["755", "500", "556", "4,245"],    // before claim 2: 56 unlocked in between (the old line said 4,301)
    ["1311", "3000", "3000", "3,689"], // no block in between: right before and after
  ];
  for (const [who, f] of [["Names Wallet", (x, left) => L.namesPublicFee(x, "alice", 0, left)], ["wallet folder", (x, left) => L.walletPublicFee(x, 0, left)]]) {
    check(who + ": everything left is total minus claimed, however much unlocked after the list was read", cases.map(([cl, ca, now]) => {
      const st = f(fresh(now), L.stillInSchedule(listRow(cl, ca))).status;
      return st.slice(st.indexOf(" Even"), st.indexOf(" You can still claim."));
    }), cases.map(c => everything(c[3])));
  }
  check("The old sum of the newer claim and the older still-locked figure is gone", [
    L.namesPublicFee(fresh("755"), "alice", 0, L.stillInSchedule(listRow("0", "700"))).status.includes("5,055"),
    L.namesPublicFee(fresh("556"), "alice", 0, L.stillInSchedule(listRow("755", "500"))).status.includes("4,301"),
  ], [false, false]);
  check("Fully unlocked between the list and the check: nothing more will unlock", [
    L.feeOverClaimLine(FEE, "3689", false, L.stillInSchedule(listRow("1311", "3600")), 0),
    L.feeOverClaimLine(FEE, "3689", false, "3600", 0), // an older, smaller figure never makes "left" smaller than the claim
  ], [
    "The fee is more than this claim: you'd pay about 481,160 LEZ to receive 3,689 LEZ. Nothing more will unlock in this schedule.",
    "The fee is more than this claim: you'd pay about 481,160 LEZ to receive 3,689 LEZ. Nothing more will unlock in this schedule.",
  ]);
  check("A cancelled schedule: only what had vested is left, nothing more will unlock", L.feeOverClaimLine(FEE, "43", false, L.stillInSchedule({ total: "1000", claimed: "0", claimable: "43", locked: "0", cancelled: true }), 0),
    "The fee is more than this claim: you'd pay about 481,160 LEZ to receive 43 LEZ. Nothing more will unlock in this schedule.");
  check("Waiting helps when what is left covers the fee, whatever the list said was locked", L.feeOverClaimLine("1000", "155", false, L.stillInSchedule(listRow("0", "100")), 0),
    "The fee is more than this claim: you'd pay about 1,000 LEZ to receive 155 LEZ. If you wait until more has unlocked, one fee covers a bigger claim.");
  const prvAfter = L.walletPrivateConfirmAfterFee(L.walletPrivateConfirmBeforeFee(listRow("0", "700"), fresh("755"), "Private/x"),
    { ok: true, summary: fresh("755") }, 0, {});
  check("The private sheets carry the same figure", [prvAfter.left, prvAfter.fee.message.includes(everything("5,000")), L.privateFeeText({ fee_about: FEE, available: "9038775", covered: true }, 0, { amount: "755", isToken: false, left: "5000" }).status.includes(everything("5,000"))],
    ["5000", true, true]);
  check("Main.qml passes what is left, never the old still-locked figure", [
    qml.includes("Logic.stillToUnlock"), qml.includes("root.confirm.toUnlock"), qml.includes("left: root.confirm.left"), qml.includes("root.nativeDecimals, root.confirm.left)"),
  ], [false, false, true, true]);

  // Bug 2a: a request Names Wallet has sent is not open there any more; actions still wait for it.
  const OPEN = "A request is still open in Names Wallet. Finish or withdraw it before starting another action.";
  const SENDING = "A transaction is still being sent. Wait for it to finish before starting another action.";
  const tx = "b9502e88122132bf50b636dfa600e2c27894efec080379b65c0ffae7e22e4d19";
  check("An open request asks to finish or withdraw it; a sent one only to wait; neither, nothing", [
    L.pendingSendRefusal({ writeRequest: { request: "ab", kind: "call", state: "pending" } }),
    L.pendingSendRefusal({ writeRequest: { request: "ab", kind: "call", state: "running", phase: "prove" } }),
    L.pendingSendRefusal({ writeRequest: { request: "ab", kind: "call", state: "running", phase: "confirm", tx } }),
    L.pendingSendRefusal({ writeRequest: { request: "ab", kind: "call", state: "sent", tx } }),
    L.pendingSendRefusal({ claimRequest: { request: "cd", kind: "call", state: "sent" } }),
    L.pendingSendRefusal({ claimRequest: { request: "cd", kind: "call", submitted: true, confirmed: false } }),
    L.pendingSendRefusal({ claimRequest: { request: "cd", kind: "call", state: "done", tx_hash: tx } }),
    L.pendingSendRefusal({ claimRequest: { request: "cd", state: "sent", tx }, writeRequest: { request: "ab", state: "pending" } }),
    L.pendingSendRefusal({}),
  ], [OPEN, OPEN, SENDING, SENDING, SENDING, SENDING, SENDING, OPEN, ""]);
  check("The two refusal lines are the exported constants", [L.OPEN_REQUEST_REFUSAL_LINE, L.PENDING_SEND_REFUSAL_LINE], [OPEN, SENDING]);

  // Bug 2b: a grey Check claim and a grey Add schedule say why at once, as Create does.
  const at = (name) => qml.indexOf('objectName: "' + name + '"');
  const block = (name) => qml.slice(at(name), qml.indexOf("\n                    }", at(name)) + 1);
  check("Check claim, Add schedule and a claim hidden by another schedule's open claim show the reason without a press", [
    at("vest.claimPendingSendNote") > at("vest.checkClaimButton") && at("vest.claimPendingSendNote") < at("vest.schedulePendingSendNote"),
    qml.includes("id: checkClaimAction"),
    block("vest.claimPendingSendNote").includes("root.pendingSendBlocked && !checkClaimAction.live"),
    block("vest.claimPendingSendNote").includes("text: root.pendingSendRefusalText"),
    at("vest.importPendingSendNote") > qml.indexOf("ImportRow {}") && at("vest.importPendingSendNote") < at("vest.importResult"),
    block("vest.importPendingSendNote").includes("root.pendingSendBlocked && root.busy"),
    at("vest.claimWaitsForOtherNote") > at("vest.checkClaimWaitLine") && at("vest.claimWaitsForOtherNote") < at("vest.setupDoneLine"),
  ], [true, true, true, true, true, true, true]);
  check("Once pressed, the red line is the only copy of the reason", [
    block("vest.claimPendingSendNote").includes('!(root.resultAt === "claim" && root.selected !== null && (root.resultFor === "" || String(root.selected.id) === root.resultFor)'),
    block("vest.claimPendingSendNote").includes("&& root.resultLine === root.pendingSendRefusalText)"),
    block("vest.importPendingSendNote").includes('!(root.resultAt === "import" && root.resultLine === root.pendingSendRefusalText)'),
  ], [true, true, true]);
  // The claim's red line shows only for the schedule it was said for (resultFor); so does the hiding.
  check("The claim's red line and the note's hiding test the same schedule", qml.includes('active: root.resultAt === "claim" && root.receiving && root.selected !== null && (root.resultFor === "" || String(root.selected.id) === root.resultFor)'), true);

  // Bug 3: Names Wallet's page is called Activity.
  check("A refused send points to Names Wallet's Activity page, and History is named nowhere in the app", [
    L.sendFailedLine({ state: "failed", error: "the wallet couldn't send it" }, "the new schedule"),
    /History/.test(readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8")), /History/.test(qml),
  ], ["Names Wallet couldn't send the new schedule. It says why in Names Wallet (its notice and its Activity page).", false, false]);

  check("render.py shows each fix", ["claim-fee-later-read", "sent-request-reason", "grey-check-claim-reason", "claim-waits-for-other-reason", "send-refused-activity"]
    .every(n => renderPy.includes('"' + n + '"')), true);
}

// ── Paying out LEZ: what creating costs, amounts not worth claiming, and a form that stays still ──
{
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  const profile = JSON.parse(readFileSync(new URL("./module/core/network/lez-testnet.json", import.meta.url), "utf8"));
  const net = { chain_id: profile.channel_id, program: profile.programs.vesting.id };
  const other = { chain_id: "11".repeat(32), program: net.program };
  check("Measured fees belong to the built-in testnet profile's chain and Vest program", L.MEASURED_ON, net);

  const at = (kind, network, seen) => L.lezScheduleFees(kind, network, seen);
  check("Measured fees by kind, and only where they were measured", [
    at("linear", net).create, at("cliff-linear", net).create, at("milestone", net).create, at("linear", net).claim,
    at("linear", other), at("linear", { chain_id: net.chain_id, program: "Other" }).create, at("linear", null).claim,
  ], ["734968", "737688", "754120", "500000", { create: "", createSeen: false, claim: "", claimSeen: false }, "", ""]);

  let seen = L.rememberFee(null, net, "claim", "", "473368");
  seen = L.rememberFee(seen, net, "create", "linear", "703976");
  check("A fee read this session is used first, for its own kind and network", [
    at("linear", net, seen), at("milestone", net, seen).create, at("linear", other, seen).claim,
    at("linear", other, L.rememberFee(seen, other, "claim", "", "9")), L.rememberFee(seen, net, "claim", "", "") === seen, L.rememberFee(seen, net, "claim", "", "0") === seen, L.rememberFee(null, {}, "claim", "", "5"),
  ], [
    { create: "703976", createSeen: true, claim: "473368", claimSeen: true }, "754120", "",
    { create: "", createSeen: false, claim: "9", claimSeen: true }, true, true, null,
  ]);
  const sum = { claimable: "161", is_token: false, fee_simulated: true, estimated_fee: "473368" };
  check("Only a public LEZ claim of the current Vest says what claiming costs", [
    L.claimFeeSeen({ id: 1 }, sum), L.claimFeeSeen({ id: 1, earlier: true }, sum), L.claimFeeSeen({}, { ...sum, is_token: true }),
    L.claimFeeSeen({}, { ...sum, fee_simulated: false }), L.claimFeeSeen({}, { ...sum, revert_reason: "x" }), L.claimFeeSeen({}, null),
  ], ["473368", "", "", "", "", ""]);

  const M = at("linear", net), S = at("linear", net, seen), NONE = at("linear", other);
  check("The fee note says where its figure comes from", [
    L.createFeeNote("names", M, 0), L.createFeeNote("wallet", M, 0), L.createFeeNote("names", S, 0), L.createFeeNote("names", NONE, 0), L.createFeeNote("names", null, 0),
  ], [
    "Creating also costs a network fee on top of the amount: about 734,968 LEZ when last measured. Names Wallet shows the exact fee before anything is sent.",
    "Creating also costs a network fee on top of the amount: about 734,968 LEZ when last measured.",
    "Creating also costs a network fee on top of the amount: about 703,976 LEZ last time. Names Wallet shows the exact fee before anything is sent.",
    "There is also a network fee, paid in LEZ on top of the amount. Names Wallet shows it before anything is sent.",
    "There is also a network fee, paid in LEZ on top of the amount. Names Wallet shows it before anything is sent.",
  ]);
  check("An amount smaller than one claim's fee is warned about", [
    L.createClaimWarning("25", M, 0), L.createClaimWarning("25", S, 0), L.createClaimWarning("500000", M, 0), L.createClaimWarning("473367", S, 0) !== "",
    L.createClaimWarning("473368", S, 0), L.createClaimWarning("", M, 0), L.createClaimWarning("25", NONE, 0), L.createClaimWarning("25", null, 0),
  ], [
    "Claiming costs them about 500,000 LEZ each time (when last measured), more than the 25 LEZ you're giving. They would pay more than they get.",
    "Claiming costs them about 473,368 LEZ each time, more than the 25 LEZ you're giving. They would pay more than they get.",
    "", true, "", "", "", "",
  ]);
  check("The typed amount: nothing while empty or invalid, milestones added up once all are filled", [
    L.typedLezAmount("linear", "1,000", [], 0), L.typedLezAmount("linear", "", [], 0), L.typedLezAmount("linear", "1.5", [], 0), L.typedLezAmount("linear", "0", [], 0),
    L.typedLezAmount("milestone", "9", ["100", "200"], 0), L.typedLezAmount("milestone", "9", ["100", ""], 0), L.typedLezAmount("milestone", "9", [""], 0),
  ], ["1000", "", "", "", "300", "", ""]);
  check("A balance that can't cover amount and fee: certain, probable, fine, or unknown", [
    L.createFundsWarning("1000", "1000", NONE, 0), L.createFundsWarning("1000", "735967", M, 0), L.createFundsWarning("1000", "735968", M, 0),
    L.createFundsWarning("1000", "1001", NONE, 0), L.createFundsWarning("1000", null, M, 0), L.createFundsWarning("", "0", M, 0),
  ], [
    "The paying account holds 1,000 LEZ. That doesn't cover 1,000 LEZ and the network fee.",
    "The paying account holds 735,967 LEZ. That probably won't cover 1,000 LEZ and the network fee.", "", "", "", "",
  ]);
  const button = qml.slice(qml.indexOf('objectName: "vest.createButton"'), qml.indexOf('objectName: "vest.createPendingSendNote"'));
  check("The warnings don't touch the Create button", [button.includes("enabled: root.createAllowed\n"), button.includes("Warning"), /createAllowed:[\s\S]{0,700}Warning/.test(qml)], [true, false, false]);
}

// ── The calendar in a narrow window, and Settings' tab names ───────────────────────────────
{
  const dtf = readFileSync(new URL("./qml/kit/DateTimeField.qml", import.meta.url), "utf8");
  const qml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
  check("DateTimeField: the calendar is never wider than its room, and the time boxes share one label width", [
    dtf.includes("width: Math.max(field.width, Math.min(look.px(300), field.room))"),
    dtf.split("Layout.preferredWidth: panel.labelWidth").length - 1,
    qml.split("room: dateFields.width").length - 1,
    /endField;[^\n]*panelRight: true/.test(qml),
  ], [true, 2, 3, true]);
  check("Settings names only tabs the menu has", [qml.includes("Paying out and Receiving"), L.MENU.some(m => m.label === "Paying out")], [false, true]);
}
