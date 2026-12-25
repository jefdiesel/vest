// The Vesting mini-app's own logic, kept apart from the QML so the Node test
// (../logic.test.mjs) runs the same code the app does. The QML engine imports this
// as an ECMAScript module: `import "logic.mjs" as Logic`.
//
// The data comes from the `vesting` core module (../module): schedules, wallet accounts, the
// pre-claim summary with the simulated fee. Everything the view does with it — adapting the
// module's rows, formatting, the vesting maths for display, validation, next-unlock text, the
// fee check, the privacy disclosure and the plain result lines — lives here, tested in Node.

import * as SDK from "./NamesWalletSDK.mjs"

/// The three schedule kinds the creator can choose.
/// How long this network takes to include a send. Declared first: used by text built further down.
export const NETWORK_WAIT_TIME = "10+ minutes on this network"
export const USER_READ_TIMEOUT_MS = 60000
export const USER_READ_TIMEOUT_LINE = "The network did not answer. Try again."
export const SCAN_FOLLOW_INTERVAL_MS = 30000
export const TX_FINALITY_DEPTH = 6
export const STOP_WAITING_AFTER_MS = 180000
export const STOP_WAITING_NOTE = "This transaction may still be included; Vest keeps its id and will show the result if it lands. Stopping here unlocks the app, while the same action stays blocked for this schedule until the transaction lands or its nonce is used."
export const DETACHED_ACTION_BLOCKED_LINE = "This action already has a transaction waiting on the network. Vest won't send a second copy until that transaction lands or its nonce is used."
export const PENDING_SEND_REFUSAL_LINE = "A transaction is still being sent. Wait for it to finish before starting another action."
/// Why actions wait while a Names Wallet request is still open there (not sent yet).
export const OPEN_REQUEST_REFUSAL_LINE = "A request is still open in Names Wallet. Finish or withdraw it before starting another action."
export const KINDS = ["cliff-linear", "linear", "milestone"]

/// Native LEZ, the token of a schedule whose token is the zero account.
export const TOKEN = "LEZ"
const ZERO = "0000000000000000000000000000000000000000000000000000000000000000"

const MINUTE = 60 * 1000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR
const BASE58 = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/
const HEX = /^[0-9a-fA-F]{64}$/
// An LNS name as people type it (the module normalises and resolves it through the registry).
const NAME = /^[a-z0-9][a-z0-9._-]{0,62}$/i

function num(v) {
    var n = Number(v)
    return isFinite(n) ? n : 0
}

// ── Formatting ──────────────────────────────────────────────────────────────────────

/// 2000000 → "2,000,000".
export function grouped(digits) {
    var s = String(digits)
    return /^\d+$/.test(s) ? s.replace(/\B(?=(\d{3})+(?!\d))/g, ",") : s
}

/// "1,000,000 LEZ" — amounts are decimal text, never floats.
export function amountText(amount, token) {
    return grouped(amount) + " " + (token || TOKEN)
}

/// `abcdef…wxyz`.
export function short(text) {
    var s = String(text)
    return s.length <= 14 ? s : s.substr(0, 6) + "…" + s.substr(s.length - 4)
}

/// Vest 0.10.2 (vt2 item 1), tightened in 0.10.6: the result of a send (claim; cancel, permanent
/// and milestone are "manage"; create; transfer) stays across a tab switch until the person starts
/// another action or closes it, only when something was actually sent (`done` or sent-waiting) or
/// a send failed. Presses that sent nothing (`cancelClaim`, rejected, cancelled, expired, form
/// refusals) leave `sent` and `sendFailed` false, so they clear on a tab switch.
export const KEPT_RESULTS = ["claim", "manage", "create", "transfer"]
export function resultKept(at, bad, sendFailed, sent) {
    return KEPT_RESULTS.indexOf(String(at || "")) >= 0 && (!!sent || !!sendFailed)
}

/// Vest 0.10.2 (vt2 item 5): a Copy link says itself that it copied ("Program copied"), next to
/// where it was pressed; the old line at the page's bottom could be off-screen.
export function copyLinkText(label, what, copied) {
    return copied ? String(what || "Text") + " copied" : label
}

/// Epoch ms → "2026-11-23", the date on this computer (the person's own time, like the form's
/// dates; Vest 0.10.2, vt2 item 3: it was the UTC date, a day off in the evening west of UTC).
export function dateText(ms) {
    if (ms === null || ms === undefined || ms === "" || !isFinite(Number(ms))) return ""
    var d = new Date(Number(ms))
    if (isNaN(d.getTime())) return ""
    function two(n) { return (n < 10 ? "0" : "") + n }
    var y = d.getFullYear()
    return (y < 1000 ? ("000" + y).slice(-4) : String(y)) + "-" + two(d.getMonth() + 1) + "-" + two(d.getDate())
}

/// "yyyy-mm-dd" → epoch ms (UTC), or NaN.
export function parseDate(text) {
    return Date.parse(String(text || "").trim() + "T00:00:00Z")
}

// ── Local date and time picker ───────────────────────────────────────────────────────
// All of these use the local Date constructors. Adding 86400000 per day skips or repeats a day
// at a daylight-saving change, so the grid always builds dates from (year, month, day).

/// 42 cells (six weeks), Monday first: {day, inMonth, date} where date is local midnight in ms.
export function monthGrid(year, month) {
    var first = new Date(year, month, 1)
    var back = (first.getDay() + 6) % 7
    var start = new Date(year, month, 1 - back)
    var cells = []
    for (var i = 0; i < 42; i++)
        cells.push(new Date(start.getFullYear(), start.getMonth(), start.getDate() + i))
    return cells.map(function(d) {
        return { day: d.getDate(), inMonth: d.getMonth() === month, date: d.getTime() }
    })
}

/// Local midnight-plus-time as epoch ms.
export function atLocal(year, month, day, hour, minute) {
    return new Date(year, month, day, num(hour), num(minute), 0, 0).getTime()
}

/// The local parts of an epoch-ms moment.
export function partsOf(ms) {
    var d = new Date(ms)
    return { year: d.getFullYear(), month: d.getMonth(), day: d.getDate(),
        hour: d.getHours(), minute: d.getMinutes() }
}

/// The short time-zone name at moment `date` (a Date; now when left out), or "" when it cannot
/// say. A date across a daylight-saving change has another offset than today.
export function timeZoneName(date) {
    // From the clock offset: Basecamp's engine ignores the timeZoneName option (it gave "PM").
    var off = -(date || new Date()).getTimezoneOffset()
    if (!isFinite(off)) return ""
    if (off === 0) return "UTC"
    var h = Math.floor(Math.abs(off) / 60), m = Math.abs(off) % 60
    return "UTC" + (off < 0 ? "−" : "+") + h + (m ? ":" + (m < 10 ? "0" : "") + m : "")
}

/// "Sat 21 Nov 2026 · 09:00 (your time, EST)" — "" when there is no moment yet.
export function dateTimeText(ms) {
    if (ms === null || ms === undefined || ms < 0 || !isFinite(Number(ms))) return ""
    var d = new Date(ms)
    var week = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    var months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    function two(n) { return (n < 10 ? "0" : "") + n }
    var zone = timeZoneName(d)
    return week[d.getDay()] + " " + d.getDate() + " " + months[d.getMonth()] + " " + d.getFullYear()
        + " · " + two(d.getHours()) + ":" + two(d.getMinutes())
        + " (your time" + (zone ? ", " + zone : "") + ")"
}

/// "6 Dec 2026, 09:00" — "" when there is no moment yet.
export function dateTimeShort(ms) {
    if (ms === null || ms === undefined || ms === "" || ms < 0 || !isFinite(Number(ms))) return ""
    var d = new Date(ms)
    var months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    function two(n) { return (n < 10 ? "0" : "") + n }
    return d.getDate() + " " + months[d.getMonth()] + " " + d.getFullYear()
        + ", " + two(d.getHours()) + ":" + two(d.getMinutes())
}

/// "in 3 days", "in 5 h", "in 2 min", "now". A positive duration from `now`.
export function inText(ms, now) {
    ms = num(ms)
    if (ms <= 0) return "now"
    // Round up once, to the unit shown, then carry: never "60 s", "60 min" or "24 h".
    if (ms < MINUTE - 999) return "in " + Math.ceil(ms / 1000) + " s"
    var mins = Math.ceil(ms / MINUTE)
    if (mins < 60) return "in " + mins + " min"
    if (mins < 24 * 60) {
        var h = Math.floor(mins / 60), m = mins % 60
        return "in " + h + " h" + (m > 0 ? " " + m + " min" : "")
    }
    var hours = Math.round(ms / HOUR), d = Math.floor(hours / 24), rh = hours % 24
    return "in " + d + " day" + (d !== 1 ? "s" : "") + (rh > 0 ? " " + rh + " h" : "")
}

// ── Exact integer arithmetic for amounts ────────────────────────────────────────────
// vesting-core uses u128 amounts and an exact floor(total*(t-start)/(end-start)). Amounts
// stay decimal strings here too. BigInt is used where the engine provides it (Node tests);
// a limb-based decimal fallback gives identical results in QML, whose JS engine has no
// BigInt. No float ever touches an amount.

function norm(a) { return String(a == null ? "" : a).replace(/^0+/, "") || "0" }

export const HAS_BIGINT = typeof BigInt === "function"

/// Compare decimal strings: -1, 0, 1. Works for the full u128 range.
export function cmpDec(a, b) {
    a = norm(a); b = norm(b)
    if (a.length !== b.length) return a.length < b.length ? -1 : 1
    return a < b ? -1 : a > b ? 1 : 0
}

/// Whether the decimal `a` is at least `b`.
export function atLeast(a, b) { return cmpDec(a, b) >= 0 }

/// Whether the decimal `a` is more than `b`.
export function above(a, b) { return cmpDec(a, b) > 0 }

const LIMB = 10000000
const LIMB_DIGITS = 7

function limbs(s) {
    s = norm(s)
    var out = []
    for (var i = s.length; i > 0; i -= LIMB_DIGITS)
        out.push(parseInt(s.slice(Math.max(0, i - LIMB_DIGITS), i), 10))
    while (out.length > 0 && out[out.length - 1] === 0) out.pop()
    return out
}
function fromLimbs(a) {
    if (a.length === 0) return "0"
    var s = String(a[a.length - 1])
    for (var i = a.length - 2; i >= 0; i--) s += ("0000000" + a[i]).slice(-LIMB_DIGITS)
    return s
}
function cmpLimbs(a, b) {
    if (a.length !== b.length) return a.length < b.length ? -1 : 1
    for (var i = a.length - 1; i >= 0; i--) if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1
    return 0
}
function addLimbs(a, b) {
    var out = [], carry = 0, n = Math.max(a.length, b.length)
    for (var i = 0; i < n; i++) {
        var v = (a[i] || 0) + (b[i] || 0) + carry
        out.push(v % LIMB); carry = Math.floor(v / LIMB)
    }
    if (carry > 0) out.push(carry)
    return out
}
function subLimbs(a, b) { // a >= b
    var out = [], borrow = 0
    for (var i = 0; i < a.length; i++) {
        var v = a[i] - (b[i] || 0) - borrow
        if (v < 0) { v += LIMB; borrow = 1 } else borrow = 0
        out.push(v)
    }
    while (out.length > 0 && out[out.length - 1] === 0) out.pop()
    return out
}
function mulLimbs(a, b) {
    if (a.length === 0 || b.length === 0) return []
    var out = new Array(a.length + b.length).fill(0)
    for (var i = 0; i < a.length; i++) {
        var carry = 0
        for (var j = 0; j < b.length; j++) {
            var v = out[i + j] + a[i] * b[j] + carry
            out[i + j] = v % LIMB
            carry = Math.floor(v / LIMB)
        }
        var k = i + b.length
        while (carry > 0) {
            var v2 = out[k] + carry
            out[k] = v2 % LIMB
            carry = Math.floor(v2 / LIMB)
            k++
        }
    }
    while (out.length > 0 && out[out.length - 1] === 0) out.pop()
    return out
}
function divModLimbs(a, b) { // b > 0; returns [quotient, remainder]
    if (cmpLimbs(a, b) < 0) return [[], a]
    var q = new Array(a.length).fill(0), rem = []
    for (var i = a.length - 1; i >= 0; i--) {
        rem.unshift(a[i])
        while (rem.length > 0 && rem[rem.length - 1] === 0) rem.pop()
        var lo = 0, hi = LIMB - 1
        while (lo < hi) {
            var mid = Math.ceil((lo + hi) / 2)
            if (cmpLimbs(mulLimbs(b, [mid]), rem) <= 0) lo = mid; else hi = mid - 1
        }
        q[i] = lo
        if (lo > 0) rem = subLimbs(rem, mulLimbs(b, [lo]))
    }
    while (q.length > 0 && q[q.length - 1] === 0) q.pop()
    return [q, rem]
}

/// Exact `a - b` for decimal strings (a >= b).
export function decSub(a, b) { return fromLimbs(subLimbs(limbs(a), limbs(b))) }

/// Floor of `a * b / c` with exact integer arithmetic. `a` is an amount string; `b` and
/// `c` are integer time deltas (strings keep u64 times exact). Mirrors core::math::mul_div_floor.
export function mulDivFloor(a, b, c) {
    if (norm(c) === "0" || norm(a) === "0" || norm(b) === "0") return "0"
    if (HAS_BIGINT) return (BigInt(norm(a)) * BigInt(norm(b)) / BigInt(norm(c))).toString()
    return mulDivFloorString(a, b, c)
}

/// The same result without BigInt — for QML and for cross-checking in the tests.
export function mulDivFloorString(a, b, c) {
    if (norm(c) === "0" || norm(a) === "0" || norm(b) === "0") return "0"
    return fromLimbs(divModLimbs(mulLimbs(limbs(a), limbs(b)), limbs(c))[0])
}

/// Exact sum of decimal amount strings.
export function sumAmounts(values) {
    var i, acc
    if (HAS_BIGINT) {
        acc = BigInt(0)
        for (i = 0; i < values.length; i++) acc += BigInt(norm(values[i]))
        return acc.toString()
    }
    acc = []
    for (i = 0; i < values.length; i++) acc = addLimbs(acc, limbs(values[i]))
    return fromLimbs(acc)
}

// ── Vesting maths, for display ──────────────────────────────────────────────────────

/// Total vested amount at time `t`, as a decimal string, never below 0 or above the total.
///
/// Exactly vesting-core::vested_at. For a cancelled schedule the amount is frozen at the
/// cancellation record (when the backend supplies `vestedAtCancel`). cliff-linear: nothing
/// until the cliff, then the accrued lump and linear to the end. milestone: the exact sum
/// of the tranches the creator has signalled.
export function vested(s, t) {
    s = s || {}
    var total = norm(s.total)
    if (s.cancelled && typeof s.vestedAtCancel === "string") return norm(s.vestedAtCancel)
    var v = "0"
    if (s.kind === "milestone") {
        var tr = s.tranches || [], sg = s.signalled || [], picked = []
        for (var i = 0; i < tr.length; i++) if (sg[i]) picked.push(tr[i])
        v = sumAmounts(picked)
    } else {
        var start = norm(s.start), end = norm(s.end), cliff = norm(s.cliff || 0), now = norm(t)
        if (s.kind === "cliff-linear" && cmpDec(now, cliff) < 0) v = "0"
        else if (cmpDec(now, start) <= 0) v = "0"
        else if (cmpDec(now, end) >= 0) v = total
        else v = mulDivFloor(total, decSub(now, start), decSub(end, start))
    }
    return cmpDec(v, total) > 0 ? total : norm(v)
}

/// Amount claimable right now: vested minus what the beneficiary has already claimed.
export function claimable(s, t) {
    var v = vested(s, t), c = norm(s && s.claimed)
    return cmpDec(v, c) <= 0 ? "0" : decSub(v, c)
}

/// Still locked: the part of the total not yet vested.
export function locked(s, t) {
    var v = vested(s, t), total = norm(s && s.total)
    return cmpDec(total, v) <= 0 ? "0" : decSub(total, v)
}

function iDecideMilestone(s) {
    var m = (s && s.mine) || {}
    if (m.milestone_authority) return true
    if (m.creator && (!s.milestone_authority || s.milestone_authority === s.creator)) return true
    return false
}

function nextMilestoneIndex(s) {
    var sg = (s && s.signalled) || []
    var n = Math.max(((s && s.tranches) || []).length, sg.length)
    var i = 0
    while (i < n && sg[i]) i++
    return { index: i, total: n }
}

/// Whether a milestone schedule still has at least one un-signalled tranche.
export function hasLockedMilestone(s) {
    if (!s || s.kind !== "milestone") return false
    var m = nextMilestoneIndex(s)
    return m.index < m.total
}

/// Next unlock event: { at: epoch ms or 0, text: "… on 2026-11-23 — in 3 days." }.
export function nextUnlock(s, now, iDecide) {
    s = s || {}
    if (s.kind === "milestone") {
        var m = nextMilestoneIndex(s)
        if (m.index >= m.total) return { at: 0, text: "All milestones unlocked." }
        var mine = iDecide === undefined ? iDecideMilestone(s) : !!iDecide
        if (mine) return { at: 0, text: "You say when milestone " + (m.index + 1) + " is reached: press Unlock milestones below." }
        return { at: 0, text: "Next unlock: milestone " + (m.index + 1) + " — when the creator says it's reached." }
    }
    if (s.kind === "cliff-linear" && cmpDec(now, s.cliff) < 0)
        return { at: num(s.cliff), text: "Cliff on " + dateText(s.cliff) + " — " + inText(num(s.cliff) - now, now) + "." }
    if (cmpDec(now, s.end) < 0)
        return { at: num(s.end), text: "Fully unlocked on " + dateText(s.end) + " — " + inText(num(s.end) - now, now) + "." }
    return { at: 0, text: "Fully unlocked — nothing left to unlock." }
}

/// Journey round vt1, item 9: nextUnlock whose "in 45 s" counts down between blocks.
/// `chainNow`: the chain's time from the last read (the amounts' time); `localNow`: that time
/// plus the seconds this computer counted since (countdownTime). The words never pass the event
/// before the chain does: they stay at "in 1 s" until a read shows it.
export function nextUnlockLive(s, chainNow, localNow) {
    var n = nextUnlock(s, chainNow)
    if (!(n.at > 0) || !(num(localNow) > num(chainNow))) return n
    return nextUnlock(s, Math.min(num(localNow), n.at - 1))
}

/// The time countdowns use: the chain's time `chainTime` (read at local time `readAt`) plus the
/// local time since (at most 5 min, so a stalled read doesn't run on). `localNow` alone when the
/// chain's time isn't known.
export function countdownTime(chainTime, readAt, localNow) {
    var c = num(chainTime), at = num(readAt), n = num(localNow)
    if (!(c > 0)) return n
    if (!(at > 0) || n <= at) return c
    return c + Math.min(n - at, 5 * MINUTE)
}

/// Vest 0.10.2 (vt2 item 2): the next dated moment (start, cliff or end) still ahead of `now` in a
/// schedule, or 0 (milestones, closed schedules, or all dates passed).
export function nextDatedEvent(s, now) {
    if (!s || s.kind === "milestone" || isClosed(s)) return 0
    var n = num(now), best = 0
    var dates = [s.start, s.cliff, s.end]
    for (var i = 0; i < dates.length; i++) {
        var t = num(dates[i])
        if (t > n && (best === 0 || t < best)) best = t
    }
    return best
}

/// Whether any schedule on screen still unlocks at a date: then Vest reads the chain's time every
/// minute while it is visible, so the countdown keeps going (it runs at most 5 min past a read).
export function anyUnlocking(list, now) {
    return (list || []).some(function(s) { return nextDatedEvent(s, now) > 0 })
}

/// Whether the chain's time passed a schedule's dated moment between two reads (`before`,
/// `after`): then the schedules are read again, so the amounts and tabs follow the Next line.
export function unlockPassed(list, before, after) {
    var b = num(before), a = num(after)
    if (!(b > 0) || !(a > b)) return false
    return (list || []).some(function(s) { var e = nextDatedEvent(s, b); return e > 0 && e <= a })
}

// ── Module replies ───────────────────────────────────────────────────────────────────

/// A reply of `logos.callModule(Async)("vesting", ...)` as `{ok, error, ...}`. The host may hand
/// the module's JSON text encoded once or twice; no reply, or the host's own words for a module
/// that isn't there, become a plain error (`missing: true` for the latter).
export function reply(raw) {
    var parsed = raw
    for (var depth = 0; depth < 2 && typeof parsed === "string"; depth++) {
        try { parsed = JSON.parse(parsed) } catch (error) { break }
    }
    if (parsed && typeof parsed === "object" && typeof parsed.ok === "boolean") return parsed
    // The host's own refusal: {"error":"Call refused","message":"expected integer at arg0, …"}.
    if (parsed && typeof parsed === "object" && parsed.error) {
        var why = String(parsed.message || parsed.error)
        var what = parsed.method ? " (" + parsed.method + ")" : ""
        if (/module not connected|module not reachable|not loaded|is not installed|module not found/i.test(why + " " + parsed.error))
            return { ok: false, missing: true, error: "The Vesting module isn't installed or isn't running: " + why + "." }
        return { ok: false, error: "Basecamp refused the call" + what + ": " + why }
    }
    var said = typeof raw === "string" ? raw : JSON.stringify(raw)
    if (/module not connected|module not reachable|no such (module|method)|unknown (module|method)|method not found|module not found|not loaded|is not installed/i.test(said || ""))
        return { ok: false, missing: true, error: "The Vesting module isn't installed or isn't running (" + said + "). Install it and reopen the app." }
    return { ok: false, unclear: true, error: "No answer from the Vesting module (it may still be busy, e.g. proving a private claim); try again." }
}

// ── Module data ──────────────────────────────────────────────────────────────────────

/// A schedule row of the module's `list` as the view uses it: the kind as a string, its times
/// and tranches flat, and the module's ready display strings kept.
export function fromModule(row) {
    row = row || {}
    var k = row.kind || {}
    var out = {}
    var keys = Object.keys(row)
    for (var i = 0; i < keys.length; i++) out[keys[i]] = row[keys[i]]
    out.kind = k.type || ""
    out.start = k.start || 0
    out.cliff = k.cliff || 0
    out.end = k.end || 0
    out.tranches = k.tranches || []
    out.signalled = row.signalled || []
    out.mine = row.mine || {}
    out.tokenBase58 = isNative(row.token) ? "" : (row.token_base58 || base58Of(row.token))
    // Vest 0.10.3: a listed token by its symbol (the module also sends it as token_name).
    var tokenWord = isNative(row.token) ? "" : tokenInfo(row).name
    out.tokenLabel = isNative(row.token)
        ? TOKEN
        : (tokenWord !== "" ? tokenWord : short(out.tokenBase58 || row.token))
    // Vest 0.11.3: cap long fractional display strings (e.g. 18-decimal repeating fractions)
    // to at most min(token decimals, MAX_DISPLAY_DECIMALS), trailing zeros trimmed.
    var dispFields = ["total_display", "claimed_display", "claimable_display", "locked_display", "refund_display"]
    for (var j = 0; j < dispFields.length; j++) {
        var f = dispFields[j]
        if (typeof out[f] === "string" && out[f] !== "") {
            out[f] = trimModuleDisplayAmount(out[f], row.decimals)
        }
    }
    return out
}

/// Whether a token id is native LEZ (the zero account, or empty).
export function isNative(token) {
    var t = String(token == null ? "" : token).trim()
    return t === "" || t === ZERO || t.toUpperCase() === TOKEN
}

/// The module's `create` row for one schedule of the view's form `p` by `creator`.
export function toCreateRow(p, creator) {
    var kind = { type: p.kind }
    if (p.kind === "milestone") kind.tranches = (p.tranches || []).map(String)
    else {
        kind.start = num(p.start)
        kind.end = num(p.end)
        if (p.kind === "cliff-linear") kind.cliff = num(p.cliff)
    }
    var total = p.kind === "milestone" ? sumAmounts(kind.tranches) : String(p.amount)
    var row = {
        creator: creator, beneficiary: String(p.beneficiary).trim(),
        token: isNative(p.token) ? TOKEN : String(p.token).trim(),
        total: total, kind: kind,
        cancelable: !!p.cancelable, transferable: !!p.transferable,
        cancel_authority: p.cancelAuthority ? String(p.cancelAuthority).trim() : null,
        milestone_authority: p.milestoneAuthority ? String(p.milestoneAuthority).trim() : null
    }
    if (!isNative(p.token) && p.sponsorDeposit && above(String(p.sponsorDeposit), "0")) {
        row.sponsor_deposit = String(p.sponsorDeposit)
        row.sponsor_per_claim = String(p.sponsorPerClaim || "0")
    }
    return row
}

// ── Accounts and creation validation ────────────────────────────────────────────────

/// What kind of account text this is: "hex", "base58", "name" or "" (not an account).
export function accountKind(text) {
    var s = String(text == null ? "" : text).trim()
    var m = /^(Public|Private)\/(.+)$/.exec(s)
    if (m) return BASE58.test(m[2]) ? "base58" : ""
    if (HEX.test(s)) return "hex"
    if (BASE58.test(s) && s.length >= 32) return "base58"
    if (NAME.test(s)) return "name"
    return ""
}

/// Why `text` can't be sent to the module as an account (an address or an LNS name), or "".
export function problemAccount(text) {
    var s = String(text == null ? "" : text).trim()
    if (s === "") return "Enter an address or an LNS name."
    if (accountKind(s) === "") return "That is not an address or an LNS name."
    return ""
}

/// Why `text` can't hold a schedule role (who receives it, who may cancel, who says a
/// milestone is reached), or "": an account problem, or a private account, which can't sign
/// the claim or the change.
export function problemRole(text) {
    var problem = problemAccount(text)
    if (problem !== "") return problem
    if (/^Private\//.test(String(text).trim())) return "That is a private account. Use a public address (Public/…) or an LNS name: a private account can't claim or sign for a schedule."
    return ""
}

/// The name the module's name book shows for an account ({hex: name}), or "".
export function nameOf(account, names) {
    var map = names || {}
    return map[String(account == null ? "" : account).trim().toLowerCase()] || ""
}

/// "alice · 0a1b2c…7f8e" for a known name, else just the short account.
export function labelled(account, names) {
    var raw = String(account == null ? "" : account).trim()
    var bare = raw.replace(/^(Public|Private)\//, "")
    var name = nameOf(bare, names)
    if (!name && names && bare !== "" && !HEX.test(bare)) {
        var keys = Object.keys(names)
        for (var i = 0; i < keys.length; i++) {
            if (base58Of(keys[i]) === bare) { name = names[keys[i]]; break }
        }
    }
    var shown = short(base58Of(bare))
    return name ? name + " · " + shown : shown
}

var B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"

/// A 64-hex account as base58 (how Names and the network show accounts); anything else as is.
export function base58Of(account) {
    var s = String(account == null ? "" : account)
    if (!/^[0-9a-fA-F]{64}$/.test(s)) return s
    // Plain-number long division over the bytes: QML's JavaScript engine has no BigInt.
    var bytes = []
    for (var i = 0; i < 64; i += 2) bytes.push(parseInt(s.substr(i, 2), 16))
    var digits = []
    for (var b = 0; b < bytes.length; b++) {
        var carry = bytes[b]
        for (var d = 0; d < digits.length; d++) { carry += digits[d] * 256; digits[d] = carry % 58; carry = Math.floor(carry / 58) }
        while (carry > 0) { digits.push(carry % 58); carry = Math.floor(carry / 58) }
    }
    var out = ""
    for (var k = digits.length - 1; k >= 0; k--) out += B58[digits[k]]
    for (var z = 0; z < bytes.length && bytes[z] === 0; z++) out = "1" + out
    return out
}

/// How many bytes base58 `s` decodes to, or -1 when it isn't base58. No BigInt (QML has none).
export function base58Length(s) {
    var text = String(s == null ? "" : s)
    if (text === "") return -1
    var bytes = []
    for (var i = 0; i < text.length; i++) {
        var carry = B58.indexOf(text.charAt(i))
        if (carry < 0) return -1
        for (var j = 0; j < bytes.length; j++) { carry += bytes[j] * 58; bytes[j] = carry & 255; carry = Math.floor(carry / 256) }
        while (carry > 0) { bytes.push(carry & 255); carry = Math.floor(carry / 256) }
    }
    var zeros = 0
    while (zeros < text.length && text.charAt(zeros) === "1") zeros++
    return zeros + bytes.length
}

/// How long the payout box waits after the last key before a complete address is looked up (ms).
export const PAYEE_PAUSE_MS = 1200

/// Whether what was typed in the payout box may be looked up now (Vest 0.10.4). Each look-up
/// goes to the sequencer from this computer, so partial input is never sent:
///   - `when` "typing" (a pause after a key): only a complete address, 64 hex or base58 of
///     exactly 32 bytes (with or without Public/), which the module reads on this computer.
///     A shorter base58 text is never sent: the module would take it for a name and look it up.
///     A name is never looked up while typing: every start of a name ("ali" of "alice") is
///     itself a valid name, so a pause can't tell.
///   - `when` "done" (Enter, leaving the box, or Create): a complete address or a whole name.
/// Anything that isn't an address or a name shape is never sent.
export function payeeLookupNow(text, when) {
    var s = String(text == null ? "" : text).trim()
    var kind = accountKind(s)
    if (kind === "hex") return true
    if (kind === "base58") {
        var bare = s.replace(/^(Public|Private)\//, "")
        return base58Length(bare) === 32
    }
    if (kind === "name") return when === "done"
    return false
}

/// What the user typed, checked for shape only: {ok, account, error}. The module resolves
/// names through the LNS registry and says what each one resolved to.
export function accountInput(text) {
    var typed = String(text == null ? "" : text).trim()
    var problem = problemAccount(typed)
    return problem === "" ? { ok: true, account: typed, error: "" } : { ok: false, account: "", error: problem }
}

/// "alice resolves to 0a1b…" lines for the names a module answer resolved.
export function resolvedLines(resolved) {
    return (resolved || []).map(function(r) { return r.name + " resolves to " + r.base58 + "." })
}

/// Plain warning when a linear or cliff-linear schedule's start date is already in the past, or "".
export function pastStartWarning(kind, start, now) {
    if (kind === "milestone") return ""
    var st = num(start), nw = num(now)
    if (st <= 0 || nw <= 0 || st >= nw) return ""
    return "That start date is in the past: the part already unlocked can be claimed at once."
}

/// Validate every parameter of a new schedule: { ok, errors: [...], warnings: [...] }.
/// `p.start`, `p.cliff`, `p.end` are epoch ms; `p.tranches` is an array of amount strings.
export function validateCreate(p, now) {
    p = p || {}
    var e = []
    var w = []
    var isLez = isNative(p.token)
    var unitSuffix = isLez ? " LEZ" : ""
    if (KINDS.indexOf(p.kind) < 0) e.push("Choose a schedule kind.")
    if (problemRole(p.beneficiary) !== "") e.push("Who receives it: " + problemRole(p.beneficiary))
    if (tokenProblem(p.token)) e.push(tokenProblem(p.token))
    if (p.kind !== "milestone") {
        if (!/^\d+$/.test(String(p.amount == null ? "" : p.amount)) || num(p.amount) <= 0) e.push("Amount must be more than 0" + unitSuffix + ".")
        e = e.concat(dateProblems(p))
        var pastWarn = pastStartWarning(p.kind, p.start, now)
        if (pastWarn !== "") w.push(pastWarn)
    }
    if (p.kind === "milestone") {
        var tr = p.tranches || []
        if (!Array.isArray(tr) || tr.length === 0) e.push("Add at least one milestone amount.")
        else for (var i = 0; i < tr.length; i++)
            if (!/^\d+$/.test(String(tr[i] == null ? "" : tr[i])) || num(tr[i]) <= 0) {
                e.push("Milestone " + (i + 1) + " must be more than 0" + unitSuffix + ".")
                break
            }
    }
    var spDep = String(p.sponsorDeposit == null ? "" : p.sponsorDeposit).trim()
    var spPer = String(p.sponsorPerClaim == null ? "" : p.sponsorPerClaim).trim()
    var hasSponsor = (spDep !== "" && spDep !== "0") || (spPer !== "" && spPer !== "0")
    if (hasSponsor) {
        if (isLez) e.push("A claim fee float is for token schedules only.")
        else if (!/^\d+$/.test(spDep) || !above(spDep, "0")) e.push("Float deposit must be more than 0 LEZ.")
        else if (!/^\d+$/.test(spPer) || !above(spPer, "0")) e.push("Per-claim amount must be more than 0 LEZ.")
        else if (above(spPer, spDep)) e.push("Per-claim amount can't be more than the float deposit.")
    }
    if (p.cancelAuthority && problemRole(p.cancelAuthority) !== "") e.push("Cancel authority: " + problemRole(p.cancelAuthority))
    if (p.milestoneAuthority && problemRole(p.milestoneAuthority) !== "") e.push("Milestone authority: " + problemRole(p.milestoneAuthority))
    return { ok: e.length === 0, errors: e, warnings: w }
}

/// "LEZ" (native) or a token definition account; why not, or "".
function tokenProblem(token) {
    var t = String(token == null ? "" : token).trim()
    if (isNative(t)) return ""
    var k = accountKind(t)
    return k === "hex" || k === "base58" ? "" : "Enter LEZ or a token's address."
}

function dateProblems(p) {
    var e = [], start = num(p.start), end = num(p.end), cliff = num(p.cliff || 0)
    if (!isFinite(Number(p.start)) || start <= 0) e.push("Enter a valid start date.")
    if (!isFinite(Number(p.end)) || end <= start) e.push("End date must be after the start date.")
    if (p.kind === "cliff-linear" && (!isFinite(Number(p.cliff)) || cliff <= start || cliff >= end))
        e.push("Cliff date must be between the start and end dates.")
    return e
}

// ── Pre-claim confirmation: fee, privacy, result lines ──────────────────────────────

/// Shared private accounts from the module's `accounts` rows (or wallet granted rows).
export function privateAccounts(accounts) {
    return (accounts || []).filter(function(a) {
        if (!a) return false
        return a["private"] === true
            || a.account_kind === "private"
            || String(a.account || "").indexOf("Private/") === 0
    })
}

/// Canonical "Private/<base58>" identifier for a private account row.
export function privateAccountId(a) {
    if (!a) return ""
    if (a.account) return String(a.account)
    if (a.base58) return "Private/" + String(a.base58)
    if (a.id) return "Private/" + base58Of(a.id)
    return ""
}

/// Whether the connected wallet advertises `private_call_signer` (SDK 1.1).
export function privateClaimSupported(features) {
    return (features || []).indexOf("private_call_signer") >= 0
}

/// Whether private claims can be offered right now: feature present and a private account shared.
export function privateClaimReady(features, accounts) {
    return privateClaimSupported(features) && privateAccounts(accounts).length > 0
}

/// Honest proving time on a recent Mac (shared with Names Wallet).
export const PRIVATE_PROOF_TIME = "about 5 to 10 minutes on a recent Mac"

/// Honest proving time range in minutes on a recent Mac, for both LEZ and token claims.
export function privateProofMinutes(isToken) {
    return "5 to 10"
}

/// Measured public native claim fee on the official LEZ v0.4.1 testnet
/// (docs/live/testnet-041-20261206.md: 466,192 LEZ linear, 457,832 LEZ milestone — about 500,000).
export const MEASURED_PUBLIC_CLAIM_FEE = "500000"

/// What schedule `s` still holds for its beneficiary, in base units: its total minus what was
/// claimed, which stays the same as more unlocks, so it still holds when the claim was read after
/// the list (Vest 0.11.5: adding the newer claim to the list's older "still locked" counted what
/// unlocked in between twice). Once cancelled, only what had vested by the cancel: its claimable.
/// "" when unknown.
export function stillInSchedule(s) {
    if (!s) return ""
    var digits = function(v) { var t = v !== undefined && v !== null ? String(v).trim() : ""; return /^\d+$/.test(t) ? t : "" }
    if (s.cancelled) return digits(s.claimable)
    var total = digits(s.total), claimed = digits(s.claimed)
    if (total === "" || claimed === "" || !atLeast(total, claimed)) return ""
    return decSub(total, claimed)
}

/// The warning when a LEZ claim's fee is more than the claim itself, with what to do about it; ""
/// otherwise. `fee`, `claim` and `left` (see `stillInSchedule`) are base units; what will still
/// unlock is `left` minus the claim, so both come from the claim's own read. Token claims
/// (`isToken` anything but false) aren't compared: their fee is in LEZ and the claim isn't.
/// A warning only, never a refusal: a sheet whose claim can go ahead adds `STILL_CLAIM`.
export function feeOverClaimLine(fee, claim, isToken, left, decimals) {
    var f = String(fee === null || fee === undefined ? "" : fee).trim()
    var c = String(claim === null || claim === undefined ? "" : claim).trim()
    if (isToken !== false || !/^\d+$/.test(f) || !/^\d+$/.test(c) || !above(c, "0") || !above(f, c)) return ""
    var line = "The fee is more than this claim: you'd pay about " + lezText(f, decimals) + " to receive " + lezText(c, decimals) + "."
    var rest = String(left === null || left === undefined ? "" : left).trim()
    if (/^\d+$/.test(rest)) {
        // The claim is part of what is left; a smaller `left` can only be an older row: nothing more.
        var all = atLeast(rest, c) ? rest : c
        if (!above(all, c)) line += " Nothing more will unlock in this schedule."
        else if (atLeast(all, f)) line += " If you wait until more has unlocked, one fee covers a bigger claim."
        else line += " Even everything left in this schedule (" + lezText(all, decimals) + ") is less than the fee."
    }
    return line
}
const STILL_CLAIM = " You can still claim."

/// Extra explanation lines under Network fee on the private-claim sheet: why the fee is fixed per
/// proof, what will be left in the paying account, and a warning when a public claim is cheaper.
/// `opts`: `{ isToken, claimAmount, payer, names, decimals }`.
/// Returns `{ explain, leaves, smaller }` (empty strings when not applicable).
export function privateFeeNotes(check, opts) {
    if (!check || check.reverts || !check.fee_about || !above(String(check.fee_about), "0"))
        return { explain: "", leaves: "", smaller: "" }
    var o = opts || {}
    var isTok = !!o.isToken
    var dec = o.decimals
    var feeAbout = String(check.fee_about)
    var explain = "A private claim costs about this much whatever the amount: it pays for the proof."
        + (isTok ? "" : " Claiming publicly costs about " + lezText(MEASURED_PUBLIC_CLAIM_FEE, dec) + ".")
    var leaves = ""
    var avail = check.available !== null && check.available !== undefined ? String(check.available).trim() : ""
    if (check.covered === true && avail !== "" && atLeast(avail, feeAbout)) {
        var rem = decSub(avail, feeAbout)
        var who = o.payer ? labelled(o.payer, o.names) : (check.payer ? labelled(check.payer, o.names) : "")
        leaves = "Leaves about " + lezText(rem, dec) + " in " + (who || "the paying account") + "."
    }
    var smaller = ""
    var claimAmt = o.claimAmount !== null && o.claimAmount !== undefined ? String(o.claimAmount).trim() : ""
    // Only when a public claim is both cheaper than this one and worth it: its fee under the claim.
    if (!isTok && /^\d+$/.test(claimAmt) && above(feeAbout, claimAmt) && above(claimAmt, MEASURED_PUBLIC_CLAIM_FEE)) {
        smaller = "For a claim this small, claiming publicly is cheaper."
    }
    return { explain: explain, leaves: leaves, smaller: smaller }
}

/// Busy label for the private-claim action button while Names Wallet checks, proves, sends or confirms.
export function privateBusyLabel(request) {
    var r = request || {}
    if (isSentWaiting(r)) return "Sent"
    if (r.state === "running") {
        var phase = String(r.phase || "")
        if (phase === "submit") return "Sending…"
        if (phase === "confirm" || requestTx(r) !== "") return "Sent"
        return "Proving in Names…"
    }
    return "Working…"
}

/// Busy label for the wallet-folder private-claim action button:
/// `"Starting…"` before the job starts, `"Proving…"` while proving locally, and `"Sent"` once the
/// transaction hash exists (never `"Proving…"` after the private claim is sent).
export function walletPrivateClaimBusyLabel(walletPrivateJob) {
    if (!walletPrivateJob) return "Starting…"
    if (clean(String(walletPrivateJob.txHash || "")).trim() !== "") return "Sent"
    return "Proving…"
}

/// Plain-words explanation of a `quote.refusal` code from Names Wallet.
export function privateRefusalText(code) {
    var c = String(code || "")
    if (c === "fee_short") return "Your public account doesn't hold enough LEZ for the fee. Add LEZ to it, then Check claim again."
    if (c === "reverts") return "The network would refuse this claim. Nothing was sent."
    if (c === "over_max_fee") return "The network fee is above Vest's safety limit. Try again later when fees are lower. Nothing was sent."
    if (c === "signer_debit") return "This claim would take more than the fee from your public account, so Names Wallet refused it. Nothing was sent."
    return "Names Wallet refused this claim. Nothing was sent."
}

/// Format `private_claim_check`'s reply for the confirmation sheet: `{fee, status, ok, action}`,
/// plus `alarm: true` when the fee is more than the claim (the claim stays possible).
/// `claim`: `{ amount, isToken, left }`, for that comparison.
export function privateFeeText(check, decimals, claim) {
    if (!check) return { fee: "Working out the fee…", status: "", ok: false, action: "" }
    var about = check.fee_about_display || (check.fee_about ? lezText(check.fee_about, decimals) : "")
    var atMost = check.fee_at_most_display || (check.fee_at_most ? lezText(check.fee_at_most, decimals) : "")
    var feeLine = about
        ? "About " + about + (atMost && atMost !== about ? " (at most " + atMost + ")" : "")
        : "Working out the fee…"
    if (check.reverts) {
        var rev = check.action || ("The network would refuse this claim" + (check.revert_reason ? ": " + clean(check.revert_reason) : "") + ". Nothing was sent.")
        return { fee: feeLine, status: rev, ok: false, action: rev }
    }
    var cl = claim || {}
    var over = feeOverClaimLine(check.fee_about, cl.amount, cl.isToken, cl.left, decimals)
    if (check.covered === true) {
        if (over !== "") return { fee: feeLine, status: over + STILL_CLAIM, ok: true, action: "", alarm: true }
        var have = check.available_display || (check.available ? lezText(check.available, decimals) : "")
        var res = check.reserve_display || (check.reserve ? lezText(check.reserve, decimals) : "")
        var okLine = "Fee check: ok" + (have ? " (holds " + have + (res ? "; reserves " + res : "") + ")" : "")
        return { fee: feeLine, status: okLine, ok: true, action: "" }
    }
    if (check.refused && check.refusal && check.refusal !== "fee_short") {
        var why = check.action || privateRefusalText(check.refusal)
        return { fee: feeLine, status: why, ok: false, action: why }
    }
    var shortDisp = check.short_by_display || (check.short_by && above(check.short_by, "0") ? lezText(check.short_by, decimals) : "")
    var shortMsg = check.action || (shortDisp ? "Not enough LEZ for the fee: add at least " + shortDisp + ", then Check claim again." : privateRefusalText(check.refusal || "fee_short"))
    return { fee: feeLine, status: over !== "" ? shortMsg + " " + over : shortMsg, ok: false, action: shortMsg }
}

/// Whether an open private-claim request can still be withdrawn (pending, or running before submit).
export function privateCanWithdraw(request) {
    var r = request || {}
    if (r.state === "pending") return true
    if (r.state === "running") {
        var p = String(r.phase || "")
        return p !== "submit" && p !== "confirm"
    }
    return false
}

/// Live status line for a private-claim request as Names Wallet checks, proves and sends it.
export function privatePhaseLine(request, nowMs, isToken) {
    var r = request || {}
    if (isSentWaiting(r)) return sentWaitingLine(r)
    var approx = privateProofMinutes(isToken)
    if (r.state === "pending") {
        if (r.check === "needs_prover") return "Names Wallet needs a one-time download to prove private claims on this computer; approve it in Names Wallet."
        if (r.check === "ready") return "Approve it in Names Wallet."
        if (r.check === "failed") return r.error ? "Names Wallet couldn't check the claim: " + clean(r.error) : "Names Wallet couldn't check the claim. Nothing was sent."
        return "Names Wallet is working out the fee…"
    }
    if (r.state === "running") {
        var phase = String(r.phase || "")
        if (phase === "plan" || phase === "simulate") return "Checking again…"
        if (phase === "prove") {
            var started = num(r.prove_started || r.started || r.decided || r.created)
            if (started > 0 && started < 1e12) started = started * 1000
            var now = num(nowMs)
            var elapsed = started > 0 && now > started ? Math.floor((now - started) / 60000) : 0
            var soFar = elapsed < 1 ? "less than 1 min so far" : elapsed + " min so far"
            return "Names Wallet is proving the claim on this computer: " + soFar + ", usually about " + approx + " minutes on a recent Mac. You can keep using Basecamp."
        }
        if (phase === "submit" || phase === "confirm") return sentWaitingLine(r)
        return "Names Wallet is working on the claim…"
    }
    return requestLine(r, "the private claim")
}

// ── Plain words for the screen ────────────────────────────────────────────────────────

/// Native LEZ uses whole units (0 decimals) unless the network profile says otherwise.
export const DECIMALS = 0

/// "1,000" LEZ (0 decimals) → "1000", or "1.5" (2 decimals) → "150", or "" when it isn't a
/// positive amount with at most `decimals` decimals. Exact: works on the digits, never on floats.
export function toBase(text, decimals) {
    var d = (decimals === undefined || decimals === null) ? DECIMALS : Number(decimals)
    var raw = String(text == null ? "" : text).trim()
    // Commas only as thousands separators of the whole part ("1,000" / "1,000.5"): a decimal comma
    // ("1,5") or a stray one is refused, never read as a 10x larger amount.
    var point = raw.indexOf(".")
    if (d <= 0 && point >= 0) return ""
    var whole = point < 0 ? raw : raw.slice(0, point)
    if (whole.indexOf(",") >= 0 && !/^\d{1,3}(,\d{3})+$/.test(whole)) return ""
    if (point >= 0 && raw.slice(point).indexOf(",") >= 0) return ""
    var s = raw.replace(/,/g, "")
    var m = /^(\d*)(?:\.(\d*))?$/.exec(s)
    if (!m || (m[1] === "" && (m[2] || "") === "")) return ""
    var frac = m[2] || ""
    if (frac.length > d) return ""
    while (frac.length < d) frac += "0"
    var out = ((m[1] || "") + frac).replace(/^0+/, "")
    return out === "" ? "" : out
}

/// Why `text` isn't a valid positive LEZ amount, or "" when it is. `what` names the field.
export function amountProblem(text, what, decimals) {
    var d = (decimals === undefined || decimals === null) ? DECIMALS : Number(decimals)
    if (toBase(text, d) !== "") return ""
    var label = what || "Amount"
    var raw = String(text == null ? "" : text).trim()
    if (raw === "") return label + ": enter how much LEZ."
    var point = raw.indexOf(".")
    if (d <= 0) {
        var whole0 = point < 0 ? raw : raw.slice(0, point)
        var commas0 = whole0.indexOf(",") < 0 || /^\d{1,3}(,\d{3})+$/.test(whole0)
        if (point >= 0 && commas0 && raw.slice(point).indexOf(",") < 0) {
            var s0 = raw.replace(/,/g, "")
            var m0 = /^(\d*)\.(\d*)$/.exec(s0)
            if (m0 && (m0[1] !== "" || m0[2] !== "")) {
                if (/^0*$/.test(m0[1]) && /^0*$/.test(m0[2])) return label + " must be more than 0 LEZ."
                return label + ": LEZ comes in whole numbers (1000, not 0.5)."
            }
        }
        if (/^\d+,\d{1,2}$/.test(raw)) return label + ": LEZ comes in whole numbers (1000, not 0.5)."
        if (point < 0 && commas0 && /^0+$/.test(raw.replace(/,/g, ""))) return label + " must be more than 0 LEZ."
        return label + ": enter a whole number of LEZ, for example 1000."
    }
    if (/^\d+,\d{1,2}$/.test(raw) || (point >= 0 && raw.slice(point).indexOf(",") >= 0))
        return label + ": use a dot for decimals (1.5, not 1,5)."
    var whole = point < 0 ? raw : raw.slice(0, point)
    var commasOk = whole.indexOf(",") < 0 || /^\d{1,3}(,\d{3})+$/.test(whole)
    if (commasOk) {
        var s = raw.replace(/,/g, "")
        var m = /^(\d*)(?:\.(\d*))?$/.exec(s)
        if (m && (m[1] !== "" || (m[2] || "") !== "")) {
            if ((m[2] || "").length > d) return label + ": LEZ has at most " + d + " decimals."
            return label + " must be more than 0 LEZ."
        }
    }
    return label + ": enter a number of LEZ, for example 1000 or 0.5."
}

/// Fully claimed: everything was paid to the beneficiary.
export function isFullyClaimed(s) {
    s = s || {}
    return String(s.total || "") !== "" && norm(s.claimed) === norm(s.total)
}

/// Nothing changes any more: cancelled or fully claimed. (A cancelled schedule may still hold
/// what had vested by the cancel: the program keeps that claimable by the beneficiary.)
export function isClosed(s) {
    s = s || {}
    return !!s.cancelled || isFullyClaimed(s)
}

/// Vest 0.10.3: a claim of schedule `s` takes everything left: nothing is locked any more (all
/// vested, or cancelled), so after it the schedule is fully claimed and nothing more unlocks.
export function claimTakesTheRest(s) {
    if (!s) return false
    if (s.cancelled || isFullyClaimed(s)) return true
    return s.locked !== undefined && s.locked !== null && String(s.locked) !== "" && !above(String(s.locked), "0")
}

/// Nothing left to do for anyone: closed, and nothing claimable.
export function isFinished(s) {
    s = s || {}
    return isClosed(s) && !above(s.claimable || "0", "0")
}

/// True when the schedule is fully claimed on chain, the module knows the block at which
/// that claimed amount was first seen, and fewer than 6 blocks have passed since (fallback
/// when no persisted pending-send record is present).
export function claimChainUnconfirmed(s) {
    if (!s || !isFullyClaimed(s)) return false
    if (s.claim_not_final === true) return true
    var seen = Number(s.claimed_block) || 0
    var tip = Number(s.chain_tip) || 0
    var depth = Number(s.claim_finality_depth) > 0 ? Number(s.claim_finality_depth) : TX_FINALITY_DEPTH
    if (seen > 0 && tip > 0) {
        return tip < seen || (tip - seen) < depth
    }
    return false
}

function scheduleMatchesPending(s, targetId, targetAddr) {
    if (!s) return false
    var sid = String(s.id == null ? "" : s.id)
    var wantId = String(targetId == null ? "" : targetId)
    if (sid !== "" && wantId !== "" && sid === wantId) return true
    var wantAddr = normalizeAccountKey(targetAddr || "")
    if (wantAddr !== "") {
        var rowAddr = normalizeAccountKey(s.address_base58 || s.address || "")
        if (rowAddr !== "" && rowAddr === wantAddr) return true
    }
    return false
}

/// The words for a schedule's status line: while a claim for it is still in flight (including
/// after block inclusion before 6-block finality, or under the 6-block chain-state fallback),
/// never say "Fully claimed." yet.
export function statusLine(s, pending) {
    s = s || {}
    var phase = pendingClaimRowPhase(s, pending)
    if (phase === "preparing") return "Preparing the claim…"
    if (phase === "included") {
        var blk = pendingClaimIncludedBlock(s, pending)
        if (blk > 0) {
            var info = pendingClaimConfirmations(s, pending)
            return info
                ? "Included in block " + grouped(blk) + " (not final yet · " + info.conf + " of " + info.depth + " blocks)."
                : "Claim included in block " + grouped(blk) + ", not final yet."
        }
        return "Claim sent, waiting for the network."
    }
    if (phase === "sent") return "Claim sent, waiting for the network."
    if (s.cancelled)
        return "Cancelled" + (s.cancelled_at ? " on " + dateText(s.cancelled_at) : "") + ". "
            + (s.refund_display || "The amount still locked") + " went back to the creator."
    if (isFullyClaimed(s)) return "Fully claimed."
    return ""
}

/// Phase of an in-flight claim for schedule `s`:
/// - `"preparing"` while preparing/signing/proving before a transaction id exists;
/// - `"included"` when seen included in a block while still checking finality (< 6 blocks deep),
///   or under the 6-block chain-state fallback when no persisted pending record is present;
/// - `"sent"` once the transaction id exists (or after an un-done block returns it to waiting);
/// - `""` when no claim is pending for `s`.
export function pendingClaimRowPhase(s, pending) {
    if (!s) return ""
    var p = pending || null
    if (p) {
        var sendJob = p.walletSendJob || null
        if (sendJob && sendJob.kind === "claim" && (sendJob.job || sendJob.pendingStart)
            && scheduleMatchesPending(s, sendJob.scheduleId, sendJob.scheduleAddress)) {
            if (clean(String(sendJob.txHash || "")).trim() === "") return "preparing"
            return Number(sendJob.includedBlock) > 0 ? "included" : "sent"
        }
        var privJob = p.walletPrivateJob || null
        if (privJob && privJob.job && scheduleMatchesPending(s, privJob.scheduleId, privJob.scheduleAddress)) {
            if (clean(String(privJob.txHash || "")).trim() === "") return "preparing"
            return Number(privJob.includedBlock) > 0 ? "included" : "sent"
        }
        var act = p.pendingAction || null
        if (act && act.kind === "claim" && scheduleMatchesPending(s, act.scheduleId, act.scheduleAddress)) {
            return Number(act.includedBlock) > 0 ? "included" : "sent"
        }
        var detList = toList(p.detachedSends)
        for (var d = 0; d < detList.length; d++) {
            var dj = detList[d]
            if (!dj || (dj.kind !== "claim" && dj.kind !== "claim_private")) continue
            if (scheduleMatchesPending(s, dj.scheduleId !== undefined ? dj.scheduleId : dj.schedule_id, dj.scheduleAddress || dj.schedule_address)) {
                return Number(dj.includedBlock || dj.included_block) > 0 ? "included" : "sent"
            }
        }
        var req = p.claimRequest || null
        var conf = p.confirm || null
        var reqSid = conf && !conf.needsHolding
            ? String(conf.id || "")
            : (req && !req.isSetup ? String(req.scheduleId || "") : "")
        if (req && reqSid !== "" && scheduleMatchesPending(s, reqSid, "")) {
            if (isSentWaiting(req) || requestTx(req) !== "" || (req.state === "running" && req.phase === "confirm")) {
                return "sent"
            }
            if (req.state === "running" && (req.phase === "submit" || req.phase === "prove" || req.phase === "plan" || req.phase === "simulate")) {
                return "preparing"
            }
        }
    }
    if (claimChainUnconfirmed(s)) return "included"
    return ""
}

function pendingClaimIncludedBlock(s, pending) {
    if (!s) return 0
    var p = pending || null
    if (p) {
        var sendJob = p.walletSendJob || null
        if (sendJob && sendJob.kind === "claim" && (sendJob.job || sendJob.pendingStart)
            && scheduleMatchesPending(s, sendJob.scheduleId, sendJob.scheduleAddress) && Number(sendJob.includedBlock) > 0) {
            return Number(sendJob.includedBlock)
        }
        var privJob = p.walletPrivateJob || null
        if (privJob && privJob.job && scheduleMatchesPending(s, privJob.scheduleId, privJob.scheduleAddress) && Number(privJob.includedBlock) > 0) {
            return Number(privJob.includedBlock)
        }
        var act = p.pendingAction || null
        if (act && act.kind === "claim" && scheduleMatchesPending(s, act.scheduleId, act.scheduleAddress) && Number(act.includedBlock) > 0) {
            return Number(act.includedBlock)
        }
        var detList = toList(p.detachedSends)
        for (var d = 0; d < detList.length; d++) {
            var dj = detList[d]
            if (!dj || (dj.kind !== "claim" && dj.kind !== "claim_private")) continue
            var dBlk = Number(dj.includedBlock || dj.included_block) || 0
            if (dBlk > 0 && scheduleMatchesPending(s, dj.scheduleId !== undefined ? dj.scheduleId : dj.schedule_id, dj.scheduleAddress || dj.schedule_address)) {
                return dBlk
            }
        }
    }
    if (claimChainUnconfirmed(s) && Number(s.claimed_block) > 0) {
        return Number(s.claimed_block)
    }
    return 0
}

/// Compute the live confirmation count to display for an included-but-not-final transaction:
/// uses the same chain tip the scan uses (`scanTip`) when it is ahead of the last poll's count,
/// capped at `depth - 1` until `wallet_send_status("tx:<hash>")` re-verifies that the tx is still
/// in that block at `>= depth` (so we never display "0 of 6" at depth 2 and never fake finality).
export function effectiveConfirmations(includedBlock, confirmations, finalityDepth, scanTip) {
    var blk = Number(includedBlock) || 0
    var depth = Number(finalityDepth) > 0 ? Number(finalityDepth) : TX_FINALITY_DEPTH
    var conf = Math.max(0, Number(confirmations) || 0)
    if (blk <= 0) return conf
    var tip = Number(scanTip) || 0
    if (tip >= blk) {
        var tipDepth = tip - blk
        var capped = Math.min(Math.max(0, depth - 1), tipDepth)
        if (capped > conf) conf = capped
    }
    return conf
}

function pendingClaimConfirmations(s, pending) {
    if (!s) return null
    var p = pending || null
    var scanTip = p ? (Number(p.scanTip) || 0) : 0
    if (p) {
        var sendJob = p.walletSendJob || null
        if (sendJob && sendJob.kind === "claim" && (sendJob.job || sendJob.pendingStart)
            && scheduleMatchesPending(s, sendJob.scheduleId, sendJob.scheduleAddress) && Number(sendJob.includedBlock) > 0) {
            var sd = Number(sendJob.finalityDepth) > 0 ? Number(sendJob.finalityDepth) : TX_FINALITY_DEPTH
            return { conf: effectiveConfirmations(sendJob.includedBlock, sendJob.confirmations, sd, scanTip), depth: sd }
        }
        var privJob = p.walletPrivateJob || null
        if (privJob && privJob.job && scheduleMatchesPending(s, privJob.scheduleId, privJob.scheduleAddress) && Number(privJob.includedBlock) > 0) {
            var pd = Number(privJob.finalityDepth) > 0 ? Number(privJob.finalityDepth) : TX_FINALITY_DEPTH
            return { conf: effectiveConfirmations(privJob.includedBlock, privJob.confirmations, pd, scanTip), depth: pd }
        }
        var act = p.pendingAction || null
        if (act && act.kind === "claim" && scheduleMatchesPending(s, act.scheduleId, act.scheduleAddress) && Number(act.includedBlock) > 0) {
            var ad = Number(act.finalityDepth) > 0 ? Number(act.finalityDepth) : TX_FINALITY_DEPTH
            return { conf: effectiveConfirmations(act.includedBlock, act.confirmations, ad, scanTip), depth: ad }
        }
        var detList = toList(p.detachedSends)
        for (var d = 0; d < detList.length; d++) {
            var dj = detList[d]
            if (!dj || (dj.kind !== "claim" && dj.kind !== "claim_private")) continue
            var dBlk = Number(dj.includedBlock || dj.included_block) || 0
            if (dBlk > 0 && scheduleMatchesPending(s, dj.scheduleId !== undefined ? dj.scheduleId : dj.schedule_id, dj.scheduleAddress || dj.schedule_address)) {
                var dd = Number(dj.finalityDepth || dj.finality_depth) > 0 ? Number(dj.finalityDepth || dj.finality_depth) : TX_FINALITY_DEPTH
                return { conf: effectiveConfirmations(dBlk, dj.confirmations, dd, scanTip), depth: dd }
            }
        }
    }
    if (claimChainUnconfirmed(s)) {
        var depth = Number(s.claim_finality_depth) > 0 ? Number(s.claim_finality_depth) : TX_FINALITY_DEPTH
        var conf = s.claim_confirmations !== undefined && s.claim_confirmations !== null
            ? Math.max(0, Number(s.claim_confirmations) || 0)
            : Math.max(0, (Number(s.chain_tip) || 0) - (Number(s.claimed_block) || 0))
        return { conf: effectiveConfirmations(s.claimed_block, conf, depth, scanTip), depth: depth }
    }
    return null
}

/// Whether schedule `s` currently has a pending claim in flight (wallet-folder public/private
/// claim, Names Wallet sent-waiting claim, or 6-block chain-state fallback).
export function hasPendingClaimForSchedule(s, pending) {
    return pendingClaimRowPhase(s, pending) !== ""
}

export function rowState(s, pending, hasSigner) {
    s = s || {}
    var readOnly = hasSigner === false
    var phase = pendingClaimRowPhase(s, pending)
    if (phase === "preparing") return "preparing the claim"
    if (phase === "included") {
        var blk = pendingClaimIncludedBlock(s, pending)
        if (blk > 0) {
            var info = pendingClaimConfirmations(s, pending)
            return info
                ? "Included in block " + grouped(blk) + " (not final yet · " + info.conf + " of " + info.depth + " blocks)"
                : "Included in block " + grouped(blk) + " (not final yet)"
        }
        return "claim sent, waiting for the network"
    }
    if (phase === "sent") return "claim sent, waiting for the network"
    var suffix = readOnly ? " unlocked" : " to claim"
    if (s.cancelled) return above(s.claimable || "0", "0") ? "Cancelled · " + s.claimable_display + suffix : "Cancelled"
    if (isFullyClaimed(s)) return "Fully claimed"
    var fallback = isNative(s.token) ? "0 LEZ" : tokenAmountOf("0", s)
    return (s.claimable_display || fallback) + suffix
}

/// Whether a schedule's vested and locked amounts change continuously with the clock.
export function vestsOverTime(s) {
    s = s || {}
    if (s.cancelled) return false
    if (s.kind !== "linear" && s.kind !== "cliff-linear") return false
    if (s.locked !== undefined && s.locked !== null && !above(String(s.locked), "0")) return false
    return true
}

/// Short base58 schedule code for a schedule row or raw address/code, or "" when absent.
export function scheduleCodeShort(sOrAddr) {
    if (!sOrAddr) return ""
    var raw = typeof sOrAddr === "object"
        ? (sOrAddr.address_base58 || sOrAddr.code || sOrAddr.address || "")
        : String(sOrAddr)
    raw = String(raw || "").trim()
    if (raw === "") return ""
    return short(base58Of(raw))
}

// ── Two deployments ──────────────────────────────────────────────────────
// New schedules go to Vest's current program. Schedules of the earlier deployment (the first
// testnet Vest, on its own token program) are still listed, claimed and cancelled: the module
// marks their rows `earlier: true` with `program`, `token_program` and their own deployment's
// id as `number`; their `id` (from 1,000,000,000 up) names the deployment, so the claim and
// cancel calls the view sends with it are built for the schedule's own program.

/// What the view calls the earlier deployment.
export const EARLIER_VEST = "Earlier Vest"

/// Whether a schedule row lives in the earlier Vest deployment.
export function isEarlier(s) {
    return !!(s && s.earlier === true)
}

/// The on-chain schedule id shown to the user (ScheduleState.nonce[24..32], little-endian u64),
/// never the wallet-local id. Returns `""` when the chain id is not known so callers show only
/// the short code ("Schedule 5xSHYZ…Fpfu"). Internal module calls keep using `scheduleArg(s)` (`s.id`).
export function scheduleNumber(s) {
    if (!s) return ""
    var cid = s.chain_id
    if (cid !== undefined && cid !== null && String(cid).trim() !== "") {
        var text = String(cid).trim()
        if (/^\d+$/.test(text)) return Number(text)
        return text
    }
    return ""
}

/// Plain human reference for a schedule in sentences: `"536 · 5xSHYZ…Fpfu"` when the chain id
/// is known, or `"5xSHYZ…Fpfu"` when the chain id is not known yet (never the local id).
export function scheduleRef(s, fallbackCode) {
    var num = scheduleNumber(s)
    var code = scheduleCodeShort(s) || scheduleCodeShort(fallbackCode)
    if (num !== "" && num !== undefined && num !== null) {
        return code ? (String(num) + " · " + code) : String(num)
    }
    return code
}

/// The plain mark of an earlier deployment's schedule: "Earlier Vest (VESTTEST)" for a token
/// schedule (its token's name), "Earlier Vest" for native LEZ; "" for the current deployment.
export function deploymentLabel(s) {
    if (!isEarlier(s)) return ""
    var unit = ""
    if (!isNative(s.token)) {
        var name = s.token_name ? clean(s.token_name).trim() : ""
        unit = s.tokenLabel || (name !== "" && name.toUpperCase() !== TOKEN ? name : short(s.tokenBase58 || s.token_base58 || base58Of(s.token)))
    }
    return unit ? EARLIER_VEST + " (" + unit + ")" : EARLIER_VEST
}

/// Journey round vt1, item 4: Settings' line for each earlier deployment (`network.earlier` of the
/// module's `settings`: [{program, token_program, floor_block}]): "Earlier Vest: H4BEP7…UeDN,
/// token program DtFUN7…8BzD (VESTTEST). Its schedules can still be claimed and cancelled; new
/// schedules go to Ag79cV…z4WE." The token's name comes from an earlier schedule in the list
/// (`schedules`) on that token program; with none, no name is said (the profile has none).
export function earlierVestLines(network, schedules) {
    var net = network || {}
    var current = net.program ? short(net.program) : ""
    return (net.earlier || []).filter(function(e) { return e && e.program }).map(function(e) {
        var name = ""
        ;(schedules || []).forEach(function(s) {
            if (name !== "" || !isEarlier(s) || isNative(s.token)) return
            if (String(s.program || "") !== String(e.program) && String(s.token_program || "") !== String(e.token_program || "")) return
            var n = clean(s.token_name || "").trim()
            if (n !== "" && n.toUpperCase() !== TOKEN) name = n
        })
        var tokenPart = e.token_program ? ", token program " + short(e.token_program) + (name ? " (" + name + ")" : "") : ""
        return {
            program: String(e.program),
            token_program: e.token_program ? String(e.token_program) : "",
            line: EARLIER_VEST + ": " + short(e.program) + tokenPart + ". Its schedules can still be claimed and cancelled; "
                + (current ? "new schedules go to " + current + "." : "no new schedule is made there.")
        }
    })
}

/// Journey round vt1, item 4: a Settings box's hint, "Now: Ag79cV…z4WE": a long id is shortened so
/// the hint fits a 390 px window (the full value is in the facts above). "" for no value.
export function nowHint(value) {
    var v = String(value == null ? "" : value).trim()
    if (v === "") return ""
    return "Now: " + (/^[0-9A-Za-z]{32,}$/.test(v) ? short(v) : v)
}

/// The schedule id the view sends the module for a claim or a cancel: the row's own id, which
/// names its deployment (see above), as text (Basecamp refuses a number for a text argument).
export function scheduleArg(s) {
    return s && s.id !== undefined && s.id !== null ? String(s.id) : ""
}

/// Journey round vt1, item 3: whether an answer built for schedule `s` still belongs on screen:
/// the same schedule is selected (`selected`) and a receiving tab shows it (`receiving`). A claim
/// checked while the person switched rows or tabs is dropped, never shown under another schedule.
export function sameSelection(s, selected, receiving) {
    if (!s || !selected || receiving === false) return false
    return String(s.id) === String(selected.id)
}

/// A built claim or change must be for the Vest program the schedule lives in (`program` on its
/// row): "" when it is (or either is unknown), else plain words, and nothing is sent.
export function callProgramProblem(built, s) {
    if (!built || !s || !s.program) return ""
    var programs = built.call && built.call.programs ? built.call.programs : []
    var p = built.program || (programs.length ? programs[0] : "")
    if (!p || String(p) === String(s.program)) return ""
    var ref = scheduleRef(s)
    return "Vest built this for another program than the one " + (ref ? "schedule " + ref : "this schedule")
        + " lives in, so nothing was sent. Refresh and try again."
}

/// The options Vest gives the SDK's `proposeCall` (Vest 0.10.5): `{prefer: "Public/<id>"}`, the
/// account that has to sign (a claim's beneficiary, a cancel's authority, a schedule's creator,
/// a holding set-up's owner), so Names Wallet 0.22 (`call_prefer`) ticks it on the sheet. Only a
/// well-formed "Public/<base58>" is passed: Names refuses the whole call on a private or malformed
/// prefer, so anything else gives `{}` and the person picks, as before 0.10.5.
export function callOptions(account) {
    var a = String(account || "").trim()
    return a.indexOf("Public/") === 0 && base58Length(a.slice(7)) === 32 ? { prefer: a } : {}
}

/// "Earlier schedule 536" for a schedule of the earlier deployment, "Schedule 536" for the current
/// one, using the on-chain id (`chain_id`). When the chain id is not known yet, shows only the
/// short code ("Schedule 5xSHYZ…Fpfu"), never the local id.
export function scheduleName(s) {
    var num = scheduleNumber(s)
    var word = isEarlier(s) ? "Earlier schedule" : "Schedule"
    var code = scheduleCodeShort(s)
    if (num === undefined || num === null || num === "") {
        return code ? word + " " + code : word
    }
    var text = String(num).trim()
    if (text === "") return code ? word + " " + code : word
    if (HEX.test(text) || (BASE58.test(text) && text.length >= 32))
        return word + " " + short(base58Of(text))
    return word + " " + text
}

/// "Schedule 5 · VuETD2…V8Ji" when a schedule code is known, else "Schedule 5"; "Earlier
/// schedule 5 · …" for the earlier deployment. Its mark (deploymentLabel) is not part of it: rows
/// and the detail page show the mark on a line of its own, so a narrow window never cuts it.
/// Avoids duplicating the short code when `scheduleName(s)` already carries it (read-only rows).
export function scheduleHeading(s) {
    s = s || {}
    var code = scheduleCodeShort(s)
    var name = scheduleName(s)
    if (!code) return name
    if (name.length >= code.length && name.slice(name.length - code.length) === code) return name
    return name + " · " + code
}

/// Journey round vt1, item 6: a cancel would return nothing: everything has unlocked at `now`
/// (the chain's time), so the locked amount is 0 and a cancel only costs a fee. False for a
/// cancelled schedule, or a row without its total.
export function nothingToCancel(s, now) {
    if (!s || s.cancelled) return false
    if (s.total === undefined || s.total === null || String(s.total) === "") return false
    return !above(locked(s, now), "0")
}

/// The line in place of Cancel when nothing is locked.
export const NOTHING_TO_CANCEL = "Everything in this schedule has unlocked: nothing is locked, so there is nothing to cancel. What is unlocked stays theirs to claim."

/// Vest 0.10.2 (vt2 item 6): the line in place of Make it permanent when nothing is locked (it
/// would cost a fee and change nothing), and the one line when both buttons are hidden.
export const NOTHING_TO_MAKE_PERMANENT = "Everything in this schedule has unlocked: nothing is locked, so making it permanent would change nothing. What is unlocked stays theirs to claim."
export const NOTHING_LOCKED = "Everything in this schedule has unlocked: nothing is locked, so there is nothing to cancel or make permanent. What is unlocked stays theirs to claim."

/// The one line under a schedule whose Cancel and/or Make it permanent are hidden because nothing
/// is locked: `canCancel`, `canMakePermanent` say which of the two the person would have had.
export function nothingLockedLine(canCancel, canMakePermanent) {
    if (canCancel && canMakePermanent) return NOTHING_LOCKED
    if (canCancel) return NOTHING_TO_CANCEL
    if (canMakePermanent) return NOTHING_TO_MAKE_PERMANENT
    return ""
}

/// The confirm sheet's words for a step that can't be undone.
export function confirmText(kind, s, names) {
    s = s || {}
    var code = scheduleCodeShort(s)
    var num = scheduleNumber(s)
    var hasNum = num !== "" && num !== undefined && num !== null
    var baseRef = hasNum ? (code ? num + " (" + code + ")" : String(num)) : (code || "")
    var ref = baseRef + (isEarlier(s) ? " in " + deploymentLabel(s) : "")
    var headRef = ref ? "schedule " + ref : "this schedule"
    if (kind === "cancel") {
        var isCreator = !!(s.mine && s.mine.creator)
        var target = isCreator ? "you" : (s.creator ? "its creator, " + labelled(s.creator, names) : "its creator")
        var drift = vestsOverTime(s) ? " (as of now; what has vested grows every minute, so the refund can be slightly smaller when it lands)" : ""
        return "Cancel " + headRef + "? The locked amount " + (s.locked_display || "") + drift + " goes back to " + target + ". This can't be undone."
    }
    if (kind === "irrevocable")
        return "Make " + headRef + " irrevocable? Nobody can cancel it after this. This can't be undone."
    return ""
}

function scheduleAmountLabel(s) {
    var amt = (s && s.total_display) || ""
    if (!s || isNative(s.token) || amt === "") return amt
    var nm = s.token_name ? clean(s.token_name).trim() : ""
    if (nm && nm.toUpperCase() !== TOKEN && amt.indexOf(nm) >= 0) return amt
    var b58 = s.tokenBase58 || s.token_base58 || base58Of(s.token || "")
    return b58 ? amt + " (" + short(b58) + ")" : amt
}

/// "Schedule 3 · VuETD2…V8Ji · evenly · 1.5 LEZ" (or without code when offline).
export function scheduleTitle(s) {
    s = s || {}
    var kinds = { "linear": "evenly", "cliff-linear": "cliff, then evenly", "milestone": "milestones" }
    return scheduleHeading(s) + " · " + (kinds[s.kind] || s.kind) + " · " + scheduleAmountLabel(s)
}

/// Text from outside (a network's name, a reason) made safe to show: no control or bidi
/// characters, at most 200 characters.
export function clean(text) {
    return String(text == null ? "" : text).replace(/[\u0000-\u001f\u007f‎‏‪-‮⁦-⁩]/g, "").slice(0, 200)
}

/// "https://testnet.lez.logos.co" → "testnet.lez.logos.co".
export function hostOf(url) {
    var m = /^[a-z]+:\/\/([^\/?#]+)/i.exec(String(url == null ? "" : url))
    return m ? m[1] : String(url == null ? "" : url)
}

// ── Who gets paid ───────────────────────────────────────────────────────────────────

/// What the payout box resolved to, as the line under it: `resolve_name`'s answer `{ok, name,
/// base58}` or its error. `{ok, text}`; ok false means Vest can't pay what was typed.
/// The transfer box, checked: the payout box's lookup, in the words of a move.
export function transferToLine(typed, r, signer) {
    var p = payeeLine(typed, r, signer)
    if (p.ok) p.text = p.name ? "Goes to " + clean(p.name) + " · " + short(p.base58) : "Goes to the address " + short(p.base58) + "."
    else if (signer === "wallet" && p.text === "Couldn't check this just now. Vest will check again when you create.") {
        p.text = "Couldn't check this just now. Vest will check again when you transfer."
    }
    return p
}

export function payeeLine(typed, r, signer) {
    var t = String(typed == null ? "" : typed).trim()
    if (r && r.ok && r.base58) {
        var addr = short(r.base58)
        return { ok: true, base58: r.base58, name: r.name || "", text: r.name ? "Pays " + clean(r.name) + " · " + addr : "Pays the address " + addr + "." }
    }
    var why = String((r && r.error) || "")
    if (/unknown LNS name|not registered|no such name/i.test(why)) return { ok: false, text: "No one holds the LNS name " + clean(t) + ". Check the spelling, or paste their address." }
    if (/no account in its record|publishes no account|has no owner/i.test(why)) return { ok: false, text: "Can't pay " + clean(t) + " by name yet: its record is missing its account (a Names Wallet bug being fixed). Paste their address for now." }
    if (signer === "wallet" && ((r && r.unclear === true) || /timed?\s*out|timeout|no answer/i.test(why))) {
        var kind = accountKind(t)
        if (kind === "base58" || kind === "hex") {
            return { ok: false, retry: true, proceed: true, text: "Couldn't check this just now. Vest will check again when you create." }
        }
        if (kind === "name") {
            return { ok: false, retry: true, proceed: false, text: "Couldn't look up this name just now. Try again in a moment." }
        }
        return { ok: false, retry: true, proceed: false, text: "Couldn't check this just now. Vest will check again when you create." }
    }
    if (/rate|429|busy|timed out|network|connect/i.test(why)) return { ok: false, retry: true, text: "Couldn't check " + clean(t) + " just now: " + clean(why) }
    return { ok: false, text: "That isn't an address or an LNS name Vest can find" + (why ? ": " + clean(why) : ".") }
}

/// Whether the payee lookup state stops Create from proceeding. In wallet-folder mode, a
/// syntactically valid address whose check timed out (`proceed: true`) lets Create proceed
/// (Create validates again in the module); an LNS name that couldn't be looked up still blocks.
/// In Names Wallet mode, behaviour matches 9488047 (`payee && !payee.ok && !payee.checking`).
export function payeeBlocksCreate(payee, signer) {
    if (!payee) return false
    if (payee.ok || payee.checking) return false
    if (signer === "wallet" && payee.proceed) return false
    return true
}

// ── Names Wallet ────────────────────────────────────────────────────────────────────
// The calls, retries, states and request words are the Names Wallet SDK's (NamesWalletSDK.mjs,
// copied unchanged from the Names repository); Vest keeps only its own words here.

/// Request status line for Names Wallet: always uses Vest's short-hash sent-waiting wording
/// (`sentWaitingLine`) once a transaction is sent, delegating other states to `SDK.requestLine`.
export function requestLine(request, what) {
    var r = request || {}
    if (isSentWaiting(r)) return sentWaitingLine(r)
    return SDK.requestLine(r, what)
}
export const requestOpen = SDK.requestOpen

/// Transaction hash carried on a Names Wallet request reply, or "".
export function requestTx(v) {
    var r = v || {}
    return String(r.tx || r.tx_hash || r.hash || "").trim()
}

/// Whether Names Wallet reports the transaction was already submitted and is waiting for its block
/// (progress, never a red failure).
export function isSentWaiting(v) {
    var r = v || {}
    if (r.state === "sent") return true
    if (r.submitted === true && r.confirmed === false) return true
    if (r.state === "failed" && /sent,?\s+waiting for (?:its|a) block/i.test(String(r.error || ""))) return true
    return false
}

/// Progress line when a transaction was submitted and is waiting for a block.
/// Uses the exact same waiting wording as wallet-folder mode.
export function sentWaitingLine(v) {
    var tx = requestTx(v)
    return tx ? "Sent · transaction " + short(tx) + " · waiting for the network to include it (" + NETWORK_WAIT_TIME + "). You can close this; Vest keeps checking."
              : "Sent · waiting for the network to include it (" + NETWORK_WAIT_TIME + "). You can close this; Vest keeps checking."
}

/// Live status line for a Names Wallet send waiting for 6-block finality:
/// - Once seen in a block before 6-block finality: "Included in block <N> (not final yet · <c> of 6 blocks) · transaction <short>."
/// - While not in any block (or after its block was un-done): same sent-waiting wording as wallet-folder mode.
export function namesPendingStatusLine(pa, scanTip) {
    var p = pa || {}
    var tx = String(p.tx || "").trim()
    var blk = Number(p.includedBlock) || 0
    if (tx !== "" && blk > 0) {
        var depth = Number(p.finalityDepth) > 0 ? Number(p.finalityDepth) : TX_FINALITY_DEPTH
        var conf = effectiveConfirmations(blk, p.confirmations, depth, scanTip)
        return "Included in block " + grouped(blk)
            + " (not final yet · " + conf + " of " + depth + " blocks)"
            + " · transaction " + short(tx) + "."
    }
    return sentWaitingLine({ tx: tx })
}

/// Classify one `wallet_send_status("tx:<hash>")` poll answer for a Names Wallet send:
/// - `"final"`: 6+ blocks deep and not reverted;
/// - `"reverted"`: 6+ blocks deep and reverted;
/// - `"included"`: in block `block` with `confirmations` < 6;
/// - `"pending"`: not in any block (`reorged: true` when it was previously included in an un-done block);
/// - `"unknown"`: transient RPC error (keep current state and retry).
export function namesPendingTxOutcome(pa, reply) {
    var prevBlk = Number((pa && pa.includedBlock) || 0)
    var prevConf = Number((pa && pa.confirmations) || 0)
    var r = reply || {}
    if (!r.ok) {
        return { action: "unknown", block: prevBlk, confirmations: prevConf, finalityDepth: TX_FINALITY_DEPTH, changed: false, reorged: false }
    }
    var st = String(r.state || "")
    var depth = Number(r.finality_depth) > 0 ? Number(r.finality_depth) : TX_FINALITY_DEPTH
    var blk = r.included_block !== undefined && r.included_block !== null ? Number(r.included_block) : 0
    var conf = r.confirmations !== undefined && r.confirmations !== null ? Number(r.confirmations) : 0
    if (st === "final" || (r["final"] === true && r.reverted !== true)) {
        return { action: "final", block: blk, confirmations: conf, finalityDepth: depth, changed: true, reorged: false }
    }
    if (st === "reverted" || (r["final"] === true && r.reverted === true)) {
        return { action: "reverted", block: blk, confirmations: conf, finalityDepth: depth, changed: true, reorged: false }
    }
    if (st === "included" && blk > 0) {
        return { action: "included", block: blk, confirmations: conf, finalityDepth: depth, changed: blk !== prevBlk || conf !== prevConf, reorged: false }
    }
    if (st === "pending") {
        return { action: "pending", block: 0, confirmations: 0, finalityDepth: depth, changed: prevBlk > 0, reorged: prevBlk > 0 }
    }
    return { action: "unknown", block: prevBlk, confirmations: prevConf, finalityDepth: depth, changed: false, reorged: false }
}

/// Progress wording for an open write request (create, cancel, make permanent, milestone,
/// transfer) while `watch` polls Names Wallet. Returns `{line, next}` once the person has
/// approved (`running` or `sent`), or `null` while still `pending` (keep the first prompt).
export function writeProgress(v, thing) {
    var r = v || {}
    if (isSentWaiting(r)) {
        return {
            line: sentWaitingLine(r),
            next: "Vest keeps checking and shows the result here."
        }
    }
    if (r.state === "running") {
        return {
            line: "Names Wallet is sending " + (thing || "the request") + "…",
            next: ""
        }
    }
    return null
}

/// Plain message when Names Wallet refuses a public call with reason code `fee_reserve`.
export const FEE_RESERVE_LINE = "The paying account can't cover the network fee Names Wallet holds while it sends. Add LEZ to it and try again."

/// Whether Names Wallet refused a call with reason code `fee_reserve` (paying account can't cover
/// the amount plus the fee reserve Names Wallet holds while it runs).
export function isFeeReserveFailure(v) {
    var r = v || {}
    if (r.state !== "failed" && r.state !== "rejected") return false
    if (isSentWaiting(r)) return false
    var code = String(r.reason_code || r.reason || r.code || r.error_code || r.refusal || "").trim()
    if (code === "fee_reserve") return true
    return String(r.error || "").trim() === "fee_reserve"
}

/// Whether a finished request reply should be shown as a red failure.
export function isSendFailure(v) {
    var r = v || {}
    if (isSentWaiting(r)) return false
    if (isFeeReserveFailure(r)) return true
    if (r.state === "failed" || r.state === "refused") return true
    if (r.state === "rejected" && clean(r.error || "").trim() !== "") return true
    return false
}

/// Snapshot of a schedule's mutable on-chain state before an action is sent, so a later refresh
/// can tell whether the action actually landed.
export function scheduleSnapshot(s) {
    if (!s) return null
    return {
        id: String(s.id),
        claimed: String(s.claimed || "0"),
        cancelled: !!s.cancelled,
        cancelable: !!s.cancelable,
        beneficiary: String(s.beneficiary || ""),
        signalled: (s.signalled || []).map(Boolean)
    }
}

/// Whether `after` shows that an action on `before` (from `scheduleSnapshot`) has landed.
export function scheduleActionLanded(before, after, kind) {
    if (!before || !after) return false
    if (String(before.id) !== String(after.id)) return false
    var claimedChanged = cmpDec(after.claimed || "0", before.claimed || "0") > 0
    var cancelledChanged = !before.cancelled && !!after.cancelled
    var irrevocableChanged = before.cancelable && !after.cancelable
    var beneficiaryChanged = String(after.beneficiary || "") !== String(before.beneficiary || "")
    var sigBefore = before.signalled || []
    var sigAfter = after.signalled || []
    var signalledChanged = sigAfter.length !== sigBefore.length
    for (var i = 0; !signalledChanged && i < sigAfter.length; i++) {
        if (!!sigAfter[i] !== !!sigBefore[i]) signalledChanged = true
    }
    if (kind === "claim") return claimedChanged
    if (kind === "cancel") return cancelledChanged
    if (kind === "irrevocable") return irrevocableChanged
    if (kind === "signal") return signalledChanged
    if (kind === "transfer") return beneficiaryChanged
    return claimedChanged || cancelledChanged || irrevocableChanged || signalledChanged || beneficiaryChanged
}

/// Whether Names Wallet hid the send failure reason on purpose ("the wallet couldn't send it")
/// and showed it to the person inside Names Wallet instead.
export function sendFailedInNames(v) {
    var r = v || {}
    return r.state === "failed" && !isSentWaiting(r) && String(r.error || "").trim().replace(/\.$/, "") === "the wallet couldn't send it"
}

function sanitizeReason(text) {
    return String(text == null ? "" : text).replace(/[\u0000-\u001f\u007f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, "")
}

/// Trim a Names Wallet failure/refusal reason to roughly two lines while preserving any
/// "Nothing was sent." note Names included and avoiding double trailing punctuation.
export function trimReasonTwoLines(text, maxChars) {
    var limit = Number(maxChars) > 24 ? Number(maxChars) : 136
    var s = sanitizeReason(text).replace(/\s+/g, " ").trim().replace(/\.{2,}$/, ".")
    if (s === "") return ""
    var hasNothingSent = /\bnothing was sent\b/i.test(s)
    var ensureEnd = function(str) { return /[.?!…]$/.test(str) ? str : str + "." }
    if (s.length <= limit) return ensureEnd(s)
    var tail = hasNothingSent ? "… Nothing was sent." : "…"
    var body = hasNothingSent
        ? s.replace(/\s*\bnothing was sent\.?\s*$/i, "").trim()
        : s
    var budget = Math.max(24, limit - tail.length)
    var cut = body.slice(0, budget)
    var space = cut.lastIndexOf(" ")
    if (space >= Math.floor(budget * 0.5)) cut = cut.slice(0, space)
    cut = cut.replace(/[\s,;:.\-–—(]+$/, "")
    return cut + tail
}

/// Plain grey line when the person cancels or declines a request in Names Wallet.
export const CANCELLED_IN_NAMES_LINE = "Cancelled in Names Wallet. Nothing was sent."

/// Plain result line for a finished request: progress when already sent and waiting for its block,
/// plain fee-reserve guidance when Names returned `fee_reserve`, guidance to Names Wallet when
/// Names returned its generic refusal, else the SDK's line.
export function sendFailedLine(v, thing) {
    if (isSentWaiting(v)) return sentWaitingLine(v)
    if (isFeeReserveFailure(v)) return FEE_RESERVE_LINE
    if (sendFailedInNames(v))
        return "Names Wallet couldn't send " + (thing || "the request") + ". It says why in Names Wallet (its notice and its Activity page)."
    return requestLine(v, thing)
}

/// Structured terminal result for a Names Wallet request (`failed`, `refused`, `rejected`,
/// `cancelled`, `expired`, or sent-waiting): `{line, bad, muted, openNames, keep}`.
/// - Failed or refused: red (`bad: true`, `keep: true`), Names' own reason trimmed to two lines,
///   keeping "Nothing was sent." when Names says so.
/// - Cancelled / declined by the person (without a failure reason): plain grey
///   (`bad: false`, `muted: true`, `keep: false`) "Cancelled in Names Wallet. Nothing was sent."
export function namesRequestResult(v, thing) {
    var r = v || {}
    var what = thing || "the request"
    if (isSentWaiting(r)) {
        return { line: sentWaitingLine(r), bad: false, muted: false, openNames: false, keep: true }
    }
    if (isFeeReserveFailure(r)) {
        return { line: FEE_RESERVE_LINE, bad: true, muted: false, openNames: true, keep: true }
    }
    if (sendFailedInNames(r)) {
        return { line: sendFailedLine(r, what), bad: true, muted: false, openNames: true, keep: true }
    }
    if (isSendFailure(r)) {
        var rawReason = sanitizeReason(r.error || (r.state === "refused" ? r.reason : "") || "").trim()
        var line = ""
        if (rawReason !== "") {
            if (/^Names\b/.test(rawReason)) {
                line = trimReasonTwoLines(rawReason)
            } else {
                var prefix = r.state === "refused"
                    ? "Names Wallet refused " + what + ": "
                    : "Names Wallet couldn't send " + what + ": "
                line = trimReasonTwoLines(prefix + rawReason)
            }
        } else {
            line = (r.state === "refused"
                ? "Names Wallet refused " + what
                : "Names Wallet couldn't send " + what) + ". Nothing was sent."
        }
        return { line: line, bad: true, muted: false, openNames: false, keep: true }
    }
    if (r.state === "cancelled" || r.state === "rejected") {
        return { line: CANCELLED_IN_NAMES_LINE, bad: false, muted: true, openNames: false, keep: false }
    }
    if (r.state === "expired") {
        return { line: requestLine(r, what), bad: false, muted: true, openNames: false, keep: false }
    }
    return { line: requestLine(r, what) || "Nothing was sent.", bad: false, muted: true, openNames: false, keep: false }
}

// ── Token schedules through Names Wallet 0.21 (`call_reaches_tokens`) ────────────────────

/// What Vest says when Names Wallet can't carry a public token call yet.
export const TOKEN_NAMES_UPDATE = "Update Names Wallet to 0.21.0 to create or claim token schedules publicly."
/// The same for a cancel or another change of a token schedule.
export const TOKEN_NAMES_UPDATE_MANAGE = "Update Names Wallet to 0.21.0 to cancel or change token schedules."

/// Whether Names Wallet's `propose_call` reaches the network token program's accounts.
export function namesReachesTokens(features) {
    return Array.isArray(features) && features.indexOf("call_reaches_tokens") >= 0
}

/// Why a token action can't be asked of Names Wallet ("" when it can, or when it isn't a token
/// action): `what` is "create", "claim" or "manage".
export function tokenWriteProblem(features, isToken, what) {
    if (!isToken || namesReachesTokens(features)) return ""
    return what === "manage" ? TOKEN_NAMES_UPDATE_MANAGE : TOKEN_NAMES_UPDATE
}

/// The token a claim pays, as the set-up offer names it: its name, else "token <short id>".
export function setupTokenName(r) {
    var x = r || {}
    var name = clean(x.token_name || "").trim()
    return name !== "" ? name : "token " + short(String(x.token_base58 || ""))
}

/// The offer when a public token claim needs the claimer's holding first: `{title, button, line}`.
export function holdingSetupOffer(r) {
    var token = setupTokenName(r)
    return {
        title: "Set up your " + token + " holding first?",
        button: "Set up your " + token + " holding",
        line: "Your account has no " + token + " holding yet, so it can't receive this claim. Set up your " + token + " holding first (one approval in Names Wallet); the claim follows once that has landed."
    }
}

/// A Names Wallet `propose_call` refusal in plain words: `{line, detail}`. `line` never shows
/// Names' own text or JSON; `detail` keeps it for Technical details.
export function namesCallError(error) {
    var raw = String(error == null ? "" : error)
    var detail = clean(raw)
    var said = function(line) { return { line: line, detail: detail } }
    if (/only one account of another program|another program's account|a token account/i.test(raw))
        return said("Names Wallet can't carry this call yet: it reaches the network token program's accounts, which needs Names Wallet 0.21.0 or later on Vest's network. Nothing was sent.")
    if (/token program as its root|is a token program|InitializeHolding|set up the empty holding/i.test(raw))
        return said("Names Wallet refused the token holding set-up. Update Names Wallet to 0.21.0 or later, then try again. Nothing was sent.")
    if (/request_access|not connected|hasn't been given|access was taken back/i.test(raw))
        return said("Vest isn't connected to Names Wallet any more. Connect again, then try again. Nothing was sent.")
    if (/requests waiting|last hour|too many requests/i.test(raw))
        return said("Names Wallet has too many requests from Vest waiting. Answer or reject them in Names Wallet, then try again.")
    if (/is held for the fee|fee reserve|fee_reserve/i.test(raw))
        return said(FEE_RESERVE_LINE)
    return said("Names Wallet refused this request. Nothing was sent.")
}

/// R5-1: why "My public account" isn't offered for a token schedule's claim, and what to do.
export const TOKEN_PUBLIC_CLAIM_BLOCKED = "A token schedule can be claimed to your public account only with Names Wallet 0.21.0 or later. Update Names Wallet, or claim to a private account."

/// R5-5: a typed token's check (`check_token`'s answer `r` for `text`): `{text, checking, ok,
/// error, name}`. Its error is Vest's own plain words (the canonical-token refusal).
/// Exact refusal text when a token or schedule is not from the network's canonical token program.
export const NON_CANONICAL_TOKEN = "Vest only accepts tokens made with the network's token program."

export function tokenCheckResult(text, r) {
    var x = r || {}
    // Vest 0.10.3: a listed token's symbol and decimals come with it (amounts in whole tokens).
    if (x.ok) {
        var t = tokenInfo(x)
        return { text: String(text), checking: false, ok: true, error: "", name: t.name, symbol: t.symbol, decimals: t.decimalsKnown ? t.decimals : null }
    }
    var said = x.earlier_token_program ? earlierTokenRefusal(x) : ""
    return { text: String(text), checking: false, ok: false, error: said || clean(x.error || NON_CANONICAL_TOKEN), name: "" }
}

/// Journey round vt1, item 5: the refusal for a token of the earlier token program
/// (`check_token`'s answer with `earlier_token_program`): it names the token (its name, else its
/// short definition), that program and the network's, all as the module read them.
export function earlierTokenRefusal(r) {
    var x = r || {}
    if (!x.earlier_token_program) return ""
    var name = clean(x.name || "").trim()
    var token = name !== "" ? name : (x.definition ? short(base58Of(x.definition)) : "This token")
    var current = x.token_program ? "the network's token program " + short(x.token_program) : "the network's token program"
    return token + " is a token of the earlier token program (" + short(x.earlier_token_program) + "). New schedules use " + current + ": choose a token made there, or pay in LEZ."
}

/// R5-5: the line under the token address field ("" when there is nothing to say).
export function tokenCheckLine(check) {
    if (!check) return ""
    if (check.checking) return "Checking the token…"
    if (check.error) return check.error
    return check.name ? "Token: " + check.name : ""
}

/// R5-5: why Create can't go ahead with the typed token ("" when it can): a refusal for what is in
/// the field now. A check still running, or none yet, doesn't stop it (Create checks again).
export function tokenCheckProblem(check, typed) {
    if (!check || check.checking) return ""
    if (String(check.text) !== String(typed == null ? "" : typed).trim()) return ""
    return check.ok ? "" : check.error
}

/// R5-6: the public claim sheet's one fee line.
export function publicFeeLine(account) {
    return "Names Wallet shows it before you approve. It is paid from " + (account || "this account") + "."
}

/// Fallback when a public claim's fee quote fails or times out in Names Wallet mode.
export const NAMES_PUBLIC_FEE_FALLBACK = "Couldn't estimate the fee just now. Names Wallet shows it before you approve."

/// Format `pre_claim_summary` for a Names Wallet public claim confirmation sheet (RFP U4 / Job R #3):
/// - Says `"About <fee>. Names Wallet shows the exact fee before you approve."` so the estimate
///   never reads like a fixed number.
/// - Words the fee check with `"holds <have>; Names Wallet may hold more than the fee while the
///   call runs"`, and never prints `"ok"` unless the balance covers at least the reserve Vest
///   itself computes.
/// - Says so instead when the fee is more than the LEZ claimed (`left`: see `stillInSchedule`).
/// - Always returns `ok: true` so the sheet never blocks on the estimate (Names Wallet decides).
export function namesPublicFee(summary, account, decimals, left) {
    if (!summary || !summary.fee_simulated) {
        return { fee: NAMES_PUBLIC_FEE_FALLBACK, status: "", ok: true, alarm: false }
    }
    var est = summary.estimated_fee_display || (summary.estimated_fee ? lezText(summary.estimated_fee, decimals) : "0 LEZ")
    var feeLine = "About " + est + ". Names Wallet shows the exact fee before you approve."
    if (summary.revert_reason) {
        var rev = "The network would refuse this claim: " + clean(summary.revert_reason) + ". Nothing was sent."
        return { fee: feeLine, status: rev, ok: true, alarm: true }
    }
    if (!above(summary.claimable || "0", "0")) {
        return { fee: feeLine, status: "Nothing is claimable right now.", ok: true, alarm: true }
    }
    var over = feeOverClaimLine(summary.estimated_fee, summary.claimable, summary.is_token, left, decimals)
    var haveRaw = summary.fee_available !== null && summary.fee_available !== undefined ? String(summary.fee_available).trim() : ""
    var haveDisp = summary.fee_available_display || (haveRaw !== "" && /^\d+$/.test(haveRaw) ? lezText(haveRaw, decimals) : "")
    var needRaw = String(summary.fee_needed || summary.fee_reserve || "").trim()
    var reserveKnown = /^\d+$/.test(needRaw) && above(needRaw, "0")
    var shortOfReserve = summary.fee_covered === false || (reserveKnown && haveRaw !== "" && /^\d+$/.test(haveRaw) && !atLeast(haveRaw, needRaw))
    if (shortOfReserve) {
        var shortDisp = summary.short_by_display || (summary.short_by && above(summary.short_by, "0") ? lezText(summary.short_by, decimals) : "")
        var needDisp = summary.fee_needed_display || summary.fee_reserve_display || est
        var msg = shortDisp !== ""
            ? "Not enough LEZ for the fee: add at least " + shortDisp + (haveDisp !== "" ? " (holds " + haveDisp + "; needs " + needDisp + ")" : "") + ", then Check claim again."
            : "Not enough LEZ in the paying account to cover the fee. Nothing was sent."
        return { fee: feeLine, status: over !== "" ? msg + " " + over : msg, ok: true, alarm: true }
    }
    if (over !== "") return { fee: feeLine, status: over + STILL_CLAIM, ok: true, alarm: true }
    var coversReserve = summary.fee_covered === true && reserveKnown && (haveRaw === "" || (/^\d+$/.test(haveRaw) && atLeast(haveRaw, needRaw)))
    if (haveDisp !== "") {
        var detail = "holds " + haveDisp + "; Names Wallet may hold more than the fee while the call runs"
        var statusLine = coversReserve ? ("Fee check: ok (" + detail + ")") : ("Fee check: " + detail)
        return { fee: feeLine, status: statusLine, ok: true, alarm: false }
    }
    return {
        fee: feeLine,
        status: "Names Wallet may hold more than the fee while the call runs.",
        ok: true,
        alarm: false
    }
}

/// R5-8: what the private fee step says while it runs, with the time so far.
export function privateFeeWaitLine(startedAt, now) {
    var since = Number(startedAt) > 0 && Number(now) >= Number(startedAt) ? Math.floor((Number(now) - Number(startedAt)) / 1000) : 0
    var took = since < 60 ? since + " s" : Math.floor(since / 60) + " min " + (since % 60) + " s"
    return "Names Wallet runs the claim once without proving to size the fee. This usually takes about a minute, longer on a busy computer. (" + took + " so far)"
}

/// The wait before the chain scan asks again after `failures` failed calls in a row: 2 s, 4 s,
/// 8 s, … at most a minute, so one RPC error doesn't stall the scan.
export function scanRetryDelay(failures) {
    var n = Math.max(1, Math.floor(Number(failures) || 1))
    return Math.min(60000, 2000 * Math.pow(2, n - 1))
}

/// Plain guidance when connecting to Names Wallet fails (`{noWallet, text}`).
export function connectProblem(error) {
    var s = String(error == null ? "" : error)
    if (/has no wallet|no wallet on/i.test(s))
        return {
            noWallet: true,
            text: "Names Wallet has no wallet yet. Open Names Wallet, create your wallet there (Create my wallet), then come back and press Connect again."
        }
    return { noWallet: false, text: clean(s) }
}

/// Plain display name for the current wallet in Settings (never "Names (names)").
export function walletDisplayName(w) {
    if (!w) return ""
    return w.module === "names" ? "Names Wallet" : clean(w.display_name)
}

/// What Vest says when Names Wallet is on another network than Vest's.
export const OTHER_ZONE = "Names Wallet is on another network. Switch Names Wallet to Vest's network (in Names Wallet: Settings, Network), then come back."

/// Same message, naming the active network profile when known.
export function otherZoneMessage(networkName) {
    var net = clean(networkName)
    if (!net) return OTHER_ZONE
    return "Names Wallet is on another network. Switch Names Wallet to " + net + " (in Names Wallet: Settings, Network), then come back."
}

function normHexId(v) {
    return String(v == null ? "" : v).trim().replace(/^0x/i, "").toLowerCase()
}

function normRpc(v) {
    return String(v == null ? "" : v).trim().replace(/\/+$/, "").toLowerCase()
}

/// The `get_config` zone check: "" when Names Wallet matches Vest's chain, zone and
/// (when the wallet omits zone_id) sequencer; else what to do.
export function zoneProblem(config, chainId, networkName, zoneId, rpc) {
    if (!SDK.zoneMatches(config, chainId)) return otherZoneMessage(networkName)
    var cfg = config || {}
    var zone = cfg.zone || {}
    var wantZone = normHexId(zoneId)
    var haveZone = normHexId(zone.zone_id || cfg.zone_id || "")
    if (wantZone && haveZone && wantZone !== haveZone) return otherZoneMessage(networkName)
    var wantChain = normHexId(chainId)
    var wantRpc = normRpc(rpc)
    var haveRpc = normRpc(cfg.sequencer || "")
    if (!haveZone && (wantZone || !wantChain) && wantRpc && haveRpc && wantRpc !== haveRpc)
        return otherZoneMessage(networkName)
    return ""
}

/// What the payout box resolved to through Names Wallet (the SDK's `resolve`), as the line
/// under it: `{ok, text}`, and for a name found `{via: "names", typed, account, resolved}`, the
/// account the schedule is then made for.
export function payeeFromNames(typed, r) {
    var t = String(typed == null ? "" : typed).trim()
    var x = r || {}
    if (x.ok && x.account) {
        var asked = x.forwardedFrom || x.name
        return {
            ok: true, via: "names", typed: t, account: x.account,
            resolved: [{ name: asked, base58: x.account }],
            text: x.forwardedFrom ? "Pays " + clean(x.forwardedFrom) + " (it points to " + clean(x.name) + ") · " + short(x.account)
                                  : "Pays " + clean(x.name) + " · " + short(x.account)
        }
    }
    if (x.code === "not_registered") return { ok: false, text: "No one holds the LNS name " + clean(t) + ". Check the spelling, or paste their address." }
    if (x.code === "no_account") return { ok: false, text: "Can't pay " + clean(t) + " by name: its LNS record names no account to pay. Paste their address." }
    if (x.code === "unavailable" || x.code === "missing") return { ok: false, retry: true, text: "Couldn't check " + clean(t) + " just now: " + clean(x.error || "") }
    return { ok: false, text: "That isn't an address or an LNS name Vest can find" + (x.error ? ": " + clean(x.error) : ".") }
}

/// The account a schedule is made for when Names Wallet looked up what is in the payout box
/// (`payee` from payeeFromNames, still for `typed`): "Public/<id>", else "".
export function payeeAccount(payee, typed) {
    var p = payee || {}
    return p.ok && p.via === "names" && p.account && p.typed === String(typed == null ? "" : typed).trim() ? "Public/" + p.account : ""
}

/// Two lookups race for the payout box (Names Wallet's and Vest's own). Given answer `v`
/// (payeeLine's or payeeFromNames' shape), whether the other lookup is still `waiting`, and the
/// other's earlier failed answer (or null): the answer to show now, or null to wait for the
/// other. A found account always wins; a failure waits while the other may still find it; of
/// two failures a definite one beats "couldn't check just now".
export function payeePick(v, waiting, earlier) {
    var x = v || {}
    if (x.ok) return x
    if (waiting) return null
    if (earlier && !earlier.ok && x.retry && !earlier.retry) return earlier
    return x
}

/// The address a create receipt shows for who receives it: what the payout box found at
/// submit (`payee`), else the module's own lookup of the typed name (`resolved`, create_call's
/// `[{name, base58}]`), else the address sent (`beneficiary`, maybe "Public/<id>").
export function receiptTo(payee, beneficiary, typed, resolved) {
    var p = payee || {}
    if (p.ok && p.account) return p.account
    if (p.ok && p.base58) return p.base58
    var t = String(typed == null ? "" : typed).trim().toLowerCase()
    var list = resolved || []
    for (var i = 0; i < list.length; i++)
        if (list[i] && list[i].base58 && String(list[i].name || "").toLowerCase() === t) return list[i].base58
    return base58Of(String(beneficiary == null ? "" : beneficiary).replace(/^Public\//, ""))
}

/// Delays (ms) before each retry of reading balances: 3 s, 6 s, 12 s (at most 4 tries).
export const BALANCE_RETRY_MS = [3000, 6000, 12000]

/// Wait in ms before the next balance try after `tries` tries have failed, or 0 to stop.
export function balanceRetryDelay(tries) {
    var i = Number(tries) - 1
    return i >= 0 && i < BALANCE_RETRY_MS.length ? BALANCE_RETRY_MS[i] : 0
}

/// Names `granted_accounts` + `account_balances` as the vesting module's `set_accounts` input.
/// A balance Names didn't give stays null (unknown), never "0"; a real "0" stays "0".
export function namesAccounts(granted, balances) {
    var b = {}
    ;(balances || []).forEach(function(x) {
        if (x && x.account && x.balance !== null && x.balance !== undefined && String(x.balance).trim() !== "")
            b[x.account] = String(x.balance).trim()
    })
    return ((granted && granted.accounts) || []).map(function(a) {
        return {
            account: a.account,
            account_kind: a.account_kind,
            balance: Object.prototype.hasOwnProperty.call(b, a.account) ? b[a.account] : null
        }
    })
}

/// Whether every public account in `rows` (from `namesAccounts`) has a balance.
export function balancesKnown(rows) {
    var list = rows || []
    for (var i = 0; i < list.length; i++) {
        var a = list[i]
        if (!a || a.account_kind === "private" || String(a.account || "").indexOf("Private/") === 0) continue
        if (a.balance === null || a.balance === undefined || String(a.balance).trim() === "") return false
    }
    return true
}

/// How an account's balance reads on screen: the formatted amount when known (including "0 LEZ"
/// for a real zero), "Balance not read · Refresh" after all retries fail, or "Reading…".
export function balanceText(account, failed, decimals) {
    var a = account || {}
    var known = a.balance !== null && a.balance !== undefined && String(a.balance).trim() !== ""
    if (known) return a.balance_display || lezText(a.balance, decimals)
    return failed ? "Balance not read · Refresh" : "Reading…"
}

// ── Guides ──────────────────────────────────────────────────────────────────────────

/// The steps of each role, with the current one marked: `[{n, text, state}]`, state is
/// `done`, `now` or `later`. `at` is how far the person got (0-based index of the current step).
export function guideSteps(role, at) {
    var steps = role === "pay"
        ? ["Connect Names Wallet",
           "Choose who, how much and the schedule",
           "Approve it in Names Wallet",
           "It reaches them by itself",
           "Cancel it, or make it permanent, later if you need to"]
        : ["Connect Names Wallet",
           "Your schedules appear here by themselves",
           "See what you can claim now and when the rest unlocks",
           "Claim to your public or private account",
           "Approve it in Names Wallet"]
    var details = role === "pay"
        ? ["Names Wallet asks you which of your accounts Vest may see. You approve it in Names Wallet; Vest never sees a key.",
           "Below: the account that pays, the person (address or LNS name), the amount, and when it unlocks.",
           "Names Wallet shows the payment and its fee. Nothing leaves your account until you approve.",
           "It shows up in their Vest by itself, under Unvested or Claimable. If it doesn't, send them the schedule code (Copy schedule code): they add it under Unvested, Add a schedule by code.",
           "Cancel stops what hasn't unlocked and returns it to you. Permanent means nobody can cancel."]
        : ["Names Wallet asks you which of your accounts Vest may see. You approve it in Names Wallet; Vest never sees a key.",
           "Vest looks for schedules paying your accounts on the chain and lists them under Claimable or Unvested. If one is missing, add it with its schedule code under Unvested.",
           "Choose a schedule below: it shows what is claimable now, what is still locked, and the next unlock.",
           "Press Check claim. Vest shows the amount and where it goes before anything is sent. A public claim is visible on the chain; a private claim sends to a one-time address and takes " + PRIVATE_PROOF_TIME + " to prove.",
           "Names Wallet shows the claim and its fee. Approve it there; inclusion can take " + NETWORK_WAIT_TIME + ", and a private claim proves on this computer first."]
    return steps.map(function(text, i) {
        return { n: i + 1, text: text, detail: details[i], state: i < at ? "done" : i === at ? "now" : "later" }
    })
}

/// Where a receiver is in their guide: 0 connect, 1 schedules, 2 look, 3 claim, 4 approve.
export function receiveStep(s) {
    s = s || {}
    if (!s.connected) return 0
    if (!s.schedules) return 1
    if (s.approving) return 4
    if (s.claimable) return 3
    return 2
}

/// Where a payer is in their guide: 0 connect, 1 choose, 2 approve, 3 share, 4 later.
export function payStep(s) {
    s = s || {}
    if (!s.connected) return 0
    if (s.approving) return 2
    if (s.justCreated) return 3
    if (s.manages) return 4
    return 1
}

/// What each kind of schedule means, in one sentence.
export function kindExplain(kind) {
    if (kind === "cliff-linear") return "Nothing unlocks before the cliff date. At the cliff, everything earned so far unlocks at once; after that it keeps unlocking a little every moment until the end date."
    if (kind === "milestone") return "Each part unlocks when you (or the person you name) say a milestone was reached, not on a date."
    return "It unlocks a little every moment, evenly, from the start date to the end date."
}

/// The timeline drawing of a kind: segments from 0 to 1 across, each `{from, to, kind}` with
/// kind `locked`, `cliff` (a jump), `unlocking` or `steps` (milestones).
export function timeline(kind) {
    if (kind === "cliff-linear") return [{ from: 0, to: 0.3, kind: "locked" }, { from: 0.3, to: 0.3, kind: "cliff" }, { from: 0.3, to: 1, kind: "unlocking" }]
    if (kind === "milestone") return [{ from: 0, to: 0.25, kind: "locked" }, { from: 0.25, to: 0.6, kind: "steps" }, { from: 0.6, to: 1, kind: "steps" }]
    return [{ from: 0, to: 1, kind: "unlocking" }]
}

/// What happens next, after each action: one line for the Result line.
export function nextLine(action, info) {
    info = info || {}
    if (action === "create") {
        var code = scheduleCodeShort(info.code || info.address)
        var who = code ? "Schedule " + code : (info.id !== undefined && info.id !== "" ? "Schedule " + info.id : "The schedule")
        return who + " is live. It shows up in their Vest by itself. If it doesn't, send them its schedule code (Copy schedule code, below)."
    }
    if (action === "batch") return "The schedules are live. Send each person their schedule code, or your LNS name."
    if (action === "claim") {
        // Journey round vt1, item 7: a native schedule pays LEZ, not tokens.
        var what = info.native === true ? "The " + TOKEN + " is in " : "The tokens are in "
        var where = what + (info.isPrivate ? "your private account." : info.toLabel ? info.toLabel + "." : "your account.")
        // Vest 0.10.3: the claim took the rest; nothing more unlocks.
        if (info.allClaimed) return where + " Everything is claimed."
        return where + " Come back when more unlocks" + (info.next ? " (" + info.next + ")" : "") + "."
    }
    if (action === "cancel") return "Nothing more unlocks. What had already unlocked stays theirs to claim."
    if (action === "irrevocable") return "Nobody can cancel it any more; it runs to the end."
    if (action === "signal") return "They can claim that part now."
    if (action === "transfer") return "The person receiving claims from now on; send them the schedule code."
    if (action === "import") return "It's in your list. Choose it to see what you can claim."
    if (action === "connect") return "Vest now looks for schedules paying your accounts; they show up under Claimable and Unvested."
    return ""
}

/// "" when the paying account holds enough for the schedule, else what to say. `balance` is the
/// account's LEZ in base units (text), `amount` the total in base units, `tranches` milestone parts.
/// Base units as "1,111 LEZ" (0 decimals) or "1,111.5 LEZ" when `decimals` > 0.
export function lezText(base, decimals) {
    var dec = (decimals === undefined || decimals === null) ? DECIMALS : Number(decimals)
    return fromBase(base, dec) + " LEZ"
}

/// Maximum fractional digits shown in human-facing schedule/claim amounts (exact base units stay
/// intact in Technical details and on-chain payloads).
export const MAX_DISPLAY_DECIMALS = 6

/// Vest 0.10.3: base units as whole tokens of `decimals` places, grouped, trailing zeros
/// dropped: ("1500000000000000000", 18) → "1.5", ("100000000000000000000", 18) → "100". Exact:
/// works on the digits, never on floats (100 TKNA is 10^20 base units, past 2^53). The module's
/// Rust formatter (display::whole_tokens) gives the same text.
export function fromBase(base, decimals) {
    var dec = decimalsOf(decimals)
    var d = norm(base)
    if (dec <= 0) return grouped(d)
    while (d.length <= dec) d = "0" + d
    var whole = d.slice(0, d.length - dec), frac = d.slice(d.length - dec).replace(/0+$/, "")
    return grouped(whole) + (frac ? "." + frac : "")
}

function tinyLessThan(cap) {
    var zeros = ""
    for (var i = 1; i < cap; i++) zeros += "0"
    return "< 0." + zeros + "1"
}

/// Human-facing decimal formatting from integer base-unit digits: pure string arithmetic (no
/// floats, no BigInt), at most `min(decimals, maxDecimals)` fractional digits (default 6),
/// floored (never rounded up), trailing zeros trimmed, and tiny positive values shown as
/// `"< 0.000001"` instead of `"0"`.
export function fromBaseDisplay(base, decimals, maxDecimals) {
    var dec = decimalsOf(decimals)
    var d = norm(base)
    if (dec <= 0) return grouped(d)
    var maxCap = (maxDecimals === undefined || maxDecimals === null) ? MAX_DISPLAY_DECIMALS : decimalsOf(maxDecimals)
    var cap = Math.min(dec, maxCap)
    while (d.length <= dec) d = "0" + d
    var whole = norm(d.slice(0, d.length - dec))
    var frac = d.slice(d.length - dec)
    if (cap <= 0) {
        if (whole !== "0") return grouped(whole)
        return frac.replace(/0/g, "") !== "" ? "< 1" : "0"
    }
    var shownFrac = frac.slice(0, cap).replace(/0+$/, "")
    if (whole === "0" && shownFrac === "" && frac.replace(/0/g, "") !== "") {
        return tinyLessThan(cap)
    }
    return grouped(whole) + (shownFrac ? "." + shownFrac : "")
}

/// Trim a formatted amount string (e.g. `"3.274029166666666667 TKNA"`) to at most
/// `min(tokenDecimals, maxDecimals)` fractional digits using pure string operations (no floats,
/// no BigInt), trailing zeros trimmed.
export function trimDisplayAmount(text, decimals, maxDecimals) {
    var raw = String(text == null ? "" : text)
    var m = /^\s*([0-9][0-9,]*)(?:\.([0-9]+))?(\s+.*)?$/.exec(raw)
    if (!m) return raw
    var wholeDigits = norm(m[1].replace(/,/g, ""))
    var frac = m[2] || ""
    var suffix = m[3] || ""
    if (frac === "") return grouped(wholeDigits) + suffix
    var decKnown = knownDecimals(decimals)
    var maxCap = (maxDecimals === undefined || maxDecimals === null) ? MAX_DISPLAY_DECIMALS : decimalsOf(maxDecimals)
    var cap = decKnown === null ? maxCap : Math.min(decKnown, maxCap)
    if (cap <= 0) {
        if (wholeDigits === "0" && frac.replace(/0/g, "") !== "") return "< 1" + suffix
        return grouped(wholeDigits) + suffix
    }
    var shownFrac = frac.slice(0, cap).replace(/0+$/, "")
    if (wholeDigits === "0" && shownFrac === "" && frac.replace(/0/g, "") !== "") {
        return tinyLessThan(cap) + suffix
    }
    return grouped(wholeDigits) + (shownFrac ? "." + shownFrac : "") + suffix
}

export function trimModuleDisplayAmount(text, decimals) {
    var raw = String(text == null ? "" : text)
    if (knownDecimals(decimals) !== null) return trimDisplayAmount(raw, decimals)
    var m = /^\s*[0-9][0-9,]*\.([0-9]+)/.exec(raw)
    if (m && m[1].length > 9) return trimDisplayAmount(raw, null)
    return raw
}

/// Parse a token's known decimals (`0..38`), or `null` when decimals are unknown (`null`,
/// `undefined`, `""`, or out of range).
export function knownDecimals(value) {
    if (value === null || value === undefined || value === "") return null
    var n = Number(value)
    return isFinite(n) && n >= 0 && n <= 38 && Math.floor(n) === n ? n : null
}

/// A token's decimals as the module gives them (`decimals` on a schedule, holding or token
/// check): a whole number 0..38, else 0 (an unlisted token, or a row from an older module).
export function decimalsOf(value) {
    var d = knownDecimals(value)
    return d === null ? 0 : d
}

/// What Vest knows of a token from a module row (a schedule, a holding or a `check_token` answer).
/// When the token's decimals are known (`decimals` is an integer 0..38, or the token is listed with
/// a `symbol`), amounts apply those decimals and show with the token's symbol/name ("300 Names",
/// "1.5 TKNA"). Only when decimals are unknown (`null`/`undefined`) do amounts show in "base units".
/// `{listed, decimalsKnown, symbol, name, decimals}`; never "LEZ".
export function tokenInfo(x) {
    x = x || {}
    var sym = clean(x.symbol || "").trim()
    if (sym.toUpperCase() === TOKEN) sym = ""
    var name = clean(x.token_name || x.name || "").trim()
    if (name.toUpperCase() === TOKEN) name = ""
    var dec = knownDecimals(x.decimals)
    if (sym !== "" && dec === null) dec = 0
    var label = sym || name
    var decimalsKnown = dec !== null && label !== ""
    return {
        listed: sym !== "",
        decimalsKnown: decimalsKnown,
        symbol: sym,
        name: label,
        decimals: decimalsKnown ? dec : 0
    }
}

/// The unit word for a token's amounts: its symbol/name ("Names", "TKNA") whenever decimals are
/// known; "base units of <name>" or "base units" only when decimals are unknown.
export function tokenUnit(info) {
    var t = info || {}
    var label = clean(t.symbol || t.name || "").trim()
    if (label.toUpperCase() === TOKEN) label = ""
    if ((t.decimalsKnown || t.listed) && label) return label
    return label ? "base units of " + label : "base units"
}

/// The token Create pays (Vest 0.10.3): from the paying account's holding when it has one, else
/// from the typed address's check once it has answered for that text. null while not known (the
/// check hasn't answered): Create waits, so "100" is never sent as base units of an 18-decimal
/// token.
export function createTokenInfo(holding, check, typed) {
    if (holding) return tokenInfo(holding)
    if (check && check.ok && !check.checking && String(check.text) === String(typed == null ? "" : typed).trim())
        return tokenInfo(check)
    return null
}

/// Create pressed before the typed token's check has answered.
export const TOKEN_NOT_CHECKED = "Vest is still checking the token. Try again in a moment."

export function shortOfFunds(balance, amount, tranches, decimals) {
    if (balance === null || balance === undefined || balance === "") return ""
    var need = tranches && tranches.length ? sumAmounts(tranches.map(function(t) { return String(t || "0") })) : String(amount || "0")
    if (!above(need, String(balance))) return ""
    return "This schedule needs " + lezText(need, decimals) + ", and the paying account holds " + lezText(String(balance), decimals) + ". Lower the amount, or add LEZ to the account first."
}

// ── Token selection and claim-fee sponsorship (Pay form) ────────────────────────────

/// Measured private token claim fee on the official LEZ v0.4.1 testnet (docs/live/testnet-041-20261206.md:
/// 5,967,472 paid in block 7844, 5,967,504 estimated by CLI).
export const MEASURED_TOKEN_PRIVATE_CLAIM_FEE = "5967500"

/// Holdings of `accountId` (hex or base58) from the module's `token_holdings` list.
export function holdingsForAccount(holdings, accountId) {
    var acct = String(accountId == null ? "" : accountId).trim().replace(/^Public\//, "")
    if (acct === "") return []
    var acctLower = acct.toLowerCase()
    var acctB58 = base58Of(acct)
    return (holdings || []).filter(function(h) {
        if (!h) return false
        var hHex = String(h.account || "").trim().toLowerCase()
        var hB58 = String(h.account_base58 || "").trim()
        return hHex === acctLower || (hB58 !== "" && hB58 === acctB58)
    })
}

/// Find a holding matching token definition `definition` (base58 or hex), or null.
export function findHolding(holdings, definition) {
    var def = String(definition == null ? "" : definition).trim()
    if (def === "") return null
    var defLower = def.toLowerCase()
    var defB58 = base58Of(def)
    var list = holdings || []
    for (var i = 0; i < list.length; i++) {
        var h = list[i]
        if (!h) continue
        if (String(h.definition || "").trim() === defB58) return h
        if (String(h.definition_hex || "").trim().toLowerCase() === defLower) return h
    }
    return null
}

/// Safe token display name/symbol from a holding row (never "LEZ"), or "".
export function tokenNameOf(holding) {
    if (!holding) return ""
    var raw = clean(holding.symbol || holding.name || "").trim()
    if (raw === "" || raw.toUpperCase() === TOKEN) return ""
    return raw
}

/// Choice label for a held token in "What to pay": "Acme · 87b129…xxxx" or "Token · 87b129…xxxx".
export function holdingLabel(holding) {
    if (!holding) return ""
    var nm = tokenNameOf(holding)
    var defB58 = holding.definition || base58Of(holding.definition_hex || "")
    return (nm || "Token") + (defB58 ? " · " + short(defB58) : "")
}

/// Unit word for token amount inputs and errors (Vest 0.10.3): a listed token's symbol, else
/// "base units of <name>", else "base units".
export function tokenUnitLabel(holding, definition) {
    return tokenUnit(tokenInfo(holding))
}

/// Format a base-unit token amount with its unit (never "LEZ"), in whole tokens of `decimals`
/// places (0, or left out: base units as they are).
export function tokenAmountText(amount, unit, decimals) {
    var u = clean(unit || "").trim()
    if (!u || u.toUpperCase() === TOKEN) u = "base units"
    return fromBase(amount, decimals) + " " + u
}

/// The amount field's hint for a token (Vest 0.10.3): "TKNA, e.g. 1.5" for a token with
/// decimals, "base units of Acme, e.g. 1000" for whole base units.
export function tokenAmountHint(unit, decimals) {
    var u = clean(unit || "").trim() || "base units"
    return u + (decimalsOf(decimals) > 0 ? ", e.g. 1.5" : ", e.g. 1000")
}

/// Single helper for formatting any amount (native LEZ or token) everywhere amounts show:
/// - Native LEZ (`x.token` is native/LEZ): applies `nativeDecimals` + `" LEZ"`.
/// - Token with known decimals: applies decimals + token symbol/name (e.g. `"300 Names"`, `"1.5 TKNA"`).
/// - Token with unknown decimals: keeps `"base units"` (`"300 base units of Acme"` or `"300 base units"`).
export function formatAmount(amount, x, nativeDecimals) {
    if (x && x.token !== undefined && isNative(x.token)) return lezText(amount, nativeDecimals)
    var t = tokenInfo(x)
    return tokenAmountText(amount, tokenUnit(t), t.decimalsKnown ? t.decimals : 0)
}

/// Human-facing amount formatter (same unit rules as `formatAmount`, capped to at most
/// `min(tokenDecimals, MAX_DISPLAY_DECIMALS)` fractional digits with pure string arithmetic).
export function formatDisplayAmount(amount, x, nativeDecimals, maxDecimals) {
    if (x && x.token !== undefined && isNative(x.token)) {
        var dec = (nativeDecimals === undefined || nativeDecimals === null) ? DECIMALS : decimalsOf(nativeDecimals)
        return fromBaseDisplay(amount, dec, maxDecimals) + " " + TOKEN
    }
    var t = tokenInfo(x)
    var u = clean(tokenUnit(t)).trim()
    if (!u || u.toUpperCase() === TOKEN) u = "base units"
    return fromBaseDisplay(amount, t.decimalsKnown ? t.decimals : 0, maxDecimals) + " " + u
}

/// A schedule's (or holding's) token amount in base units, as Vest shows it: "300 Names",
/// "1.5 TKNA", or "1,000 base units of Acme" when decimals are unknown.
export function tokenAmountOf(amount, x) {
    return formatAmount(amount, x)
}

/// Label for the Token row on a schedule detail card (short form kept for legacy callers).
export function tokenDetailText(s) {
    s = s || {}
    var b58 = s.tokenBase58 || s.token_base58 || base58Of(s.token || "")
    var nm = s.token_name ? clean(s.token_name).trim() : ""
    if (nm && nm.toUpperCase() !== TOKEN) return nm + " · " + short(b58)
    return short(b58)
}

/// Plain line shown to the payer for every token schedule (receipt and managed list).
export const TOKEN_SHARE_HINT = "The receiver's fixed account for this token is set up on first claim if needed."

/// Plain line shown in Names Wallet mode when the Names module cannot sign an ATA Create call.
export function namesAtaFallbackLine(tokenName, tokenBase58) {
    var nm = clean(tokenName || "").trim()
    if (nm === "" || nm.toUpperCase() === TOKEN) nm = short(String(tokenBase58 || "")) || "this token"
    return "Open Names Wallet > Tokens and add " + nm + " once, then claim here"
}

/// One-line note explaining fixed token accounts (receive addresses) under the ATA program.
export const NAMES_RECEIVE_ADDRESS_NOTE = "Each token uses one fixed receive account per owner, created with one approval when needed."

/// Plain line shown when a payer's tokens are only in their fixed account (ATA) and must be
/// moved to an ordinary token account before Vest can create a schedule (Vest `Create` cannot
/// spend directly from an ATA PDA without changing `program/`).
export function fixedAccountPayerLine(tokenName, ataAccount, signer) {
    var nm = clean(tokenName || "").trim()
    if (nm === "" || nm.toUpperCase() === TOKEN) nm = "token"
    var addr = ataAccount ? " (" + short(ataAccount) + ")" : ""
    if (signer === "wallet")
        return "Your " + nm + " is in your fixed account" + addr + ". Move the amount to an ordinary token account first, then create."
    return "Your " + nm + " is at your Names Wallet receive address" + addr + ". Move the amount to a token account in Names Wallet first, then create."
}

/// Backwards-compatible alias for Names Wallet receive-address payer line.
export function namesReceiveAddressPayerLine(tokenName, ataAccount) {
    return fixedAccountPayerLine(tokenName, ataAccount || "", "names")
}

/// Plain read-only "Paid from" line for token schedules (never a picker / choice).
export function paidFromTokenLine(payerAccount, tokenChoice, signer, names, nativeDecimals, holdingsLoaded) {
    if (payerAccount) {
        var label = labelled(payerAccount.id || payerAccount.base58, names)
        var hasBal = payerAccount.balance !== null && payerAccount.balance !== undefined && payerAccount.balance !== ""
        return hasBal ? label + " · " + lezText(payerAccount.balance, nativeDecimals) : label
    }
    if (tokenChoice && tokenChoice.hasAtaHolding) {
        var addr = tokenChoice.ataAccountBase58 ? " (" + short(tokenChoice.ataAccountBase58) + ")" : ""
        return "No ordinary token account yet — tokens are in your fixed account" + addr
    }
    if (signer !== "wallet" && holdingsLoaded === false)
        return "Checked on chain when you create in Names Wallet"
    return "No ordinary account holds this token yet"
}

/// One-sheet offer "Set up your account for <token>" shown on ALL wallets (Names Wallet signer
/// and LEZ wallet folder) before claiming when `token_account_for(beneficiary, token)` does not
/// exist yet. Shows token id, fixed address, fee, and one approval button (plus the Names Wallet
/// fallback line if the Names signer cannot sign an ATA Create).
export function ataSetupSheetOffer(info) {
    var x = info || {}
    var tokName = clean(x.tokenName || x.token_name || x.symbol || x.name || "").trim()
    var tokId = String(x.tokenBase58 || x.token_base58 || x.definition || "").trim()
    var label = (tokName !== "" && tokName.toUpperCase() !== TOKEN) ? tokName : (short(tokId) || "this token")
    var fixed = String(x.ataAccount || x.ata_account || x.account || "").trim()
    var feeDisp = String(x.feeDisplay || x.setup_fee_display || "").trim()
    var resDisp = String(x.reserveDisplay || x.setup_reserve_display || "").trim()
    var payer = String(x.feePayer || x.fee_payer || "").trim()
    var payerBal = String(x.feePayerBalanceDisplay || x.fee_payer_balance_display || "").trim()
    var feeLine = ""
    var simulated = x.signer !== "names" && (x.fee_simulated === true || x.feeSimulated === true)
    if (feeDisp !== "") {
        if (simulated) {
            feeLine = resDisp !== "" && resDisp !== feeDisp
                ? (feeDisp + " now (at most " + resDisp + " if the network fee rises before it is included)")
                : (feeDisp + " now (may change if the network fee moves before it is included)")
        } else {
            feeLine = "About " + feeDisp
            if (resDisp !== "") feeLine += " (reserves " + resDisp + ")"
        }
        if (payer !== "") feeLine += " · paid from " + short(payer) + (payerBal !== "" ? " (holds " + payerBal + ")" : "")
    }
    var revertLine = x.revert_reason ? ("The network would refuse this set-up: " + clean(x.revert_reason) + ".") : ""
    var shortfallLine = x.covered === false
        ? (revertLine !== "" ? revertLine : ("Needs at least " + (x.shortByDisplay || x.short_by_display || "") + " more LEZ"
            + (payer !== "" ? " in " + short(payer) : "") + "."))
        : revertLine
    var fallback = x.fallbackReason ? namesAtaFallbackLine(label, tokId) : ""
    return {
        title: "Set up your account for " + label,
        label: label,
        tokenLine: tokenFullLine(tokName, tokId),
        tokenId: tokId,
        fixedAddress: fixed,
        feeLine: feeLine,
        shortfallLine: shortfallLine,
        buttonLabel: "Set up your account for " + label,
        canProceed: x.covered !== false && fallback === "" && fixed !== "",
        fallbackLine: fallback,
        line: "Your fixed " + label + " account isn't set up yet. One approval creates it, then your claim goes straight into it."
    }
}

/// Full token display: "<name> · <id>" (or "<id>" when unnamed), never spoofing "LEZ".
export function tokenFullLine(name, id) {
    var b58 = base58Of(id || "") || String(id == null ? "" : id).trim()
    var nm = clean(name || "").trim()
    if (nm !== "" && nm.toUpperCase() !== TOKEN) return nm + " · " + b58
    return b58
}

/// Full "Token: <name> · <id>" value for a schedule detail card (payer and receiver).
export function tokenDetailFullText(s) {
    s = s || {}
    var b58 = s.tokenBase58 || s.token_base58 || base58Of(s.token || "")
    var info = tokenInfo(s)
    return tokenFullLine(info.name, b58)
}

/// Schedule code copied by "Copy schedule code": bare base58 address for native LEZ schedules,
/// or "<schedule_b58> token:<token_b58>" for token schedules so the receiver gets both ids.
export function scheduleShareCode(scheduleAddr, tokenAddr) {
    var sched = base58Of(scheduleAddr || "") || String(scheduleAddr == null ? "" : scheduleAddr).trim()
    if (sched === "") return ""
    if (!tokenAddr || isNative(tokenAddr)) return sched
    var tok = base58Of(tokenAddr) || String(tokenAddr).trim()
    return tok !== "" ? sched + " token:" + tok : sched
}

/// Parse pasted schedule import text: supports both old bare schedule codes and the new
/// "<schedule_b58> token:<token_b58>" format.
export function parseScheduleCode(raw) {
    var trimmed = String(raw == null ? "" : raw).trim()
    if (trimmed === "") return { ok: false, account: "", token: "", error: "Paste the schedule code the person paying you sent." }
    var parts = trimmed.split(/\s+/)
    var first = parts[0] || ""
    var token = ""
    for (var i = 1; i < parts.length; i++) {
        var m = /^token[:=](.+)$/i.exec(parts[i])
        if (m && m[1]) token = m[1].trim()
    }
    var checked = accountInput(first)
    if (!checked.ok) return { ok: false, account: "", token: "", error: checked.error }
    if (token !== "" && tokenAddressProblem(token) !== "") token = ""
    return { ok: true, account: checked.account, token: token, error: "" }
}

/// Measured 2026-12-13 on LEZ v0.4.1 current program Ag79c… at base fee 8 (docs/COSTS.md):
/// token create fee 1,521,856 (linear, 189,164 cycles / 1,068 bytes), 1,524,680 (cliff,
/// 189,509 cycles / 1,076 bytes), 1,541,264 (3 milestones, 191,554 cycles / 1,104 bytes);
/// native create fee 734,968 / 737,688 / 754,120.
/// Reserves apply the wallet's 25% declared-gas headroom on execution cycles plus wire bytes
/// (1,924,376 for 3-milestone token create; 940,832 for 3-milestone native create), rounded up
/// to the next 1,000 LEZ so cliff/milestone never under-reserve; sponsorship adds ~6,810 cycles
/// and ~162 bytes (+70,000 reserve).
export const MEASURED_TOKEN_CREATE_FEE = "1521856"
export const MEASURED_TOKEN_CREATE_RESERVE = "1925000"
export const MEASURED_TOKEN_CREATE_SPONSOR_RESERVE = "1995000"
export const MEASURED_NATIVE_CREATE_FEE = "734968"
export const MEASURED_NATIVE_CREATE_CLIFF_FEE = "737688"
export const MEASURED_NATIVE_CREATE_MILESTONE_FEE = "754120"
export const MEASURED_NATIVE_CREATE_RESERVE = "941000"

/// Native LEZ sponsor deposit in base units (always native decimals, never the paid token's
/// decimals), or "0" when sponsorship is turned off.
export function sponsorDepositBase(sponsorOn, text, nativeDecimals) {
    return sponsorOn ? toBase(text, nativeDecimals) : "0"
}

/// Filter persisted `added_tokens` to visible entries matching the active network's token program
/// (keeping entries that have no `token_program` recorded).
export function filterAddedTokens(addedTokens, tokenProgram) {
    var list = Array.isArray(addedTokens) ? addedTokens : []
    var tp = String(tokenProgram || "").trim()
    return list.filter(function(t) {
        if (!t || t.hidden) return false
        var entryTp = String(t.token_program || "").trim()
        return tp === "" || entryTp === "" || entryTp === tp
    })
}

/// Confirmation line when removing an added token that already has a pending dedicated account
/// (Step 1 may have moved LEZ there; removing hides the row but keeps the account for re-add).
export function removePendingTokenLine(label, pendingAccount) {
    var name = clean(label) || "this token"
    var acct = pendingAccount ? " (" + short(pendingAccount) + ")" : ""
    return "Your " + name + " account" + acct + " holds LEZ for set-up and will be reused if you add " + name + " again. Remove " + name + " from this list?"
}

/// Whether the Pay form's resolved beneficiary is the paying account itself (token's own account
/// for token creates, chosen creator account for native LEZ creates).
export function isSelfPayment(payee, isTokenCreate, creatorAccount, tokenPayerAccount) {
    if (!payee || !payee.ok) return false
    var payeeAddr = String(payee.base58 || payee.account || "").trim()
    if (payeeAddr === "") return false
    var payer = isTokenCreate ? tokenPayerAccount : creatorAccount
    if (!payer) return false
    var payerB58 = String(payer.base58 || base58Of(payer.id || "")).trim()
    return payerB58 !== "" && payerB58 === payeeAddr
}

/// Wallet-folder mode: when multiple accounts hold the same token, prefer the account saved for
/// that token in `added_tokens`, else the holding with the larger balance.
export function pickPreferredHolding(candidates, savedAccount) {
    var list = (candidates || []).filter(function(h) { return !!h })
    if (list.length === 0) return null
    if (list.length === 1) return list[0]
    var saved = String(savedAccount || "").trim()
    if (saved !== "") {
        var savedLower = saved.toLowerCase()
        var savedB58 = base58Of(saved)
        for (var i = 0; i < list.length; i++) {
            var h = list[i]
            var hHex = String(h.account || "").trim().toLowerCase()
            var hB58 = String(h.account_base58 || base58Of(h.account || "")).trim()
            if ((hHex !== "" && hHex === savedLower) || (hB58 !== "" && hB58 === savedB58))
                return h
        }
    }
    var best = list[0]
    for (var j = 1; j < list.length; j++) {
        if (above(String(list[j].balance || "0"), String(best.balance || "0"))) best = list[j]
    }
    return best
}

/// Unified token choices for "What to pay": lists tokens (never accounts), combining every token
/// held across ordinary public accounts (`!h.is_ata`), fixed ATA holdings (`h.is_ata`), and every
/// persisted added token, deduplicated by token definition base58.
/// On BOTH wallets, when multiple ordinary accounts hold the same token, picks the holding with
/// the largest balance (no account picker). Fixed ATA holdings are recorded separately
/// (`hasAtaHolding`, `ataAccountBase58`, `ataBalance`) because Vest `Create` requires an ordinary
/// holding account.
export function payTokenChoices(holdings, addedTokens, signer) {
    var byDef = {}
    var ordinaryGroups = {}
    var ataGroups = {}
    var order = []
    var register = function(defB58) {
        if (order.indexOf(defB58) < 0) order.push(defB58)
    }
    ;(holdings || []).forEach(function(h) {
        if (!h) return
        var defB58 = String(h.definition || base58Of(h.definition_hex || "")).trim()
        if (defB58 === "") return
        register(defB58)
        if (h.is_ata) {
            if (!ataGroups[defB58]) ataGroups[defB58] = []
            ataGroups[defB58].push(h)
        } else {
            if (!ordinaryGroups[defB58]) ordinaryGroups[defB58] = []
            ordinaryGroups[defB58].push(h)
        }
    })
    var out = []
    order.forEach(function(defB58) {
        var ordList = ordinaryGroups[defB58] || []
        var ataList = ataGroups[defB58] || []
        var pickedOrd = ordList.length ? pickPreferredHolding(ordList, "") : null
        var pickedAta = ataList.length ? pickPreferredHolding(ataList, "") : null
        var row
        if (pickedOrd) {
            row = Object.assign({}, pickedOrd, {
                definition: defB58,
                hasHolding: true,
                holdingAccount: String(pickedOrd.account || ""),
                holdingAccountBase58: String(pickedOrd.account_base58 || base58Of(pickedOrd.account || "")),
                ordinaryHoldings: ordList.slice(),
                ataHoldings: ataList.slice(),
                hasAtaHolding: !!pickedAta,
                ataAccount: pickedAta ? String(pickedAta.account || "") : "",
                ataAccountBase58: pickedAta ? String(pickedAta.account_base58 || base58Of(pickedAta.account || "")) : "",
                ataOwner: pickedAta ? String(pickedAta.owner || "") : "",
                ataOwnerBase58: pickedAta ? String(pickedAta.owner_base58 || base58Of(pickedAta.owner || "")) : "",
                ataBalance: pickedAta ? String(pickedAta.balance || "0") : "0",
                ataBalanceDisplay: pickedAta ? (pickedAta.balance_display || tokenAmountOf(pickedAta.balance, pickedAta)) : ""
            })
        } else if (pickedAta) {
            row = Object.assign({}, pickedAta, {
                definition: defB58,
                balance: "0",
                balance_display: tokenAmountOf("0", pickedAta),
                hasHolding: false,
                holdingAccount: "",
                holdingAccountBase58: "",
                ordinaryHoldings: [],
                ataHoldings: ataList.slice(),
                hasAtaHolding: true,
                ataAccount: String(pickedAta.account || ""),
                ataAccountBase58: String(pickedAta.account_base58 || base58Of(pickedAta.account || "")),
                ataOwner: String(pickedAta.owner || ""),
                ataOwnerBase58: String(pickedAta.owner_base58 || base58Of(pickedAta.owner || "")),
                ataBalance: String(pickedAta.balance || "0"),
                ataBalanceDisplay: pickedAta.balance_display || tokenAmountOf(pickedAta.balance, pickedAta)
            })
        } else {
            return
        }
        byDef[defB58] = row
        out.push(row)
    })
    ;(addedTokens || []).forEach(function(t) {
        if (!t || t.hidden) return
        var defB58 = String(t.definition || base58Of(t.definition_hex || "")).trim()
        if (defB58 === "") return
        if (byDef[defB58]) {
            if (!byDef[defB58].total_supply && t.total_supply) byDef[defB58].total_supply = t.total_supply
            return
        }
        var info = tokenInfo(t)
        var row = {
            definition: defB58,
            definition_hex: String(t.definition_hex || ""),
            name: t.name || "",
            symbol: t.symbol || "",
            decimals: info.decimals,
            balance: "0",
            balance_display: tokenAmountOf("0", t),
            total_supply: t.total_supply || "",
            total_supply_display: t.total_supply_display || "",
            hasHolding: false,
            hasAtaHolding: false,
            ordinaryHoldings: [],
            ataHoldings: [],
            ataAccount: "",
            ataAccountBase58: "",
            ataBalance: "0",
            ataBalanceDisplay: "",
            pendingAccount: "",
            holdingAccount: "",
            holdingAccountBase58: ""
        }
        byDef[defB58] = row
        out.push(row)
    })
    return out
}

/// Find the public account object in `accounts` that owns the holding for `tokenChoice` (or null).
/// Under the one-token-per-account rule, the paying account IS that token's own account.
export function tokenCreateAccount(tokenChoice, accounts) {
    if (!tokenChoice || !tokenChoice.hasHolding) return null
    var acctHex = String(tokenChoice.holdingAccount || tokenChoice.account || "").trim().toLowerCase()
    var acctB58 = String(tokenChoice.holdingAccountBase58 || tokenChoice.account_base58 || base58Of(acctHex)).trim()
    var list = accounts || []
    for (var i = 0; i < list.length; i++) {
        var a = list[i]
        if (!a || a["private"] === true) continue
        if (acctHex !== "" && String(a.id || "").trim().toLowerCase() === acctHex) return a
        if (acctB58 !== "" && String(a.base58 || "").trim() === acctB58) return a
    }
    return null
}

/// Check whether a token's paying account holds enough LEZ to pay the create network fee (plus
/// optional sponsor deposit). Returns { ok, known, checking, need, needDisplay, feeDisplay, have,
/// haveDisplay, shortBy, shortByDisplay, line }.
/// In wallet-folder mode (default when `signer !== "names"`), an unread balance returns
/// `ok: false, checking: true` so Create stays off until the balance is read. Names Wallet mode
/// keeps `ok: true` when unread so Names Wallet's own approval sheet remains unchanged.
export function tokenCreateFeeCheck(payerAccount, sponsorDepositBase, decimals, signer) {
    var sponsor = String(sponsorDepositBase || "0").trim()
    if (!/^\d+$/.test(sponsor)) sponsor = "0"
    var sponsored = above(sponsor, "0")
    var reserve = sponsored ? MEASURED_TOKEN_CREATE_SPONSOR_RESERVE : MEASURED_TOKEN_CREATE_RESERVE
    var need = sumAmounts([reserve, sponsor])
    var feeDisplay = lezText(MEASURED_TOKEN_CREATE_FEE, decimals)
    var needDisplay = lezText(need, decimals)
    if (!payerAccount || payerAccount.balance === null || payerAccount.balance === undefined || payerAccount.balance === "") {
        if (signer === "names") {
            return {
                ok: true,
                known: false,
                checking: false,
                need: need,
                needDisplay: needDisplay,
                feeDisplay: feeDisplay,
                have: "",
                haveDisplay: "",
                shortBy: "0",
                shortByDisplay: lezText("0", decimals),
                line: "Create fee (about " + feeDisplay + ", reserves " + needDisplay + ") is paid by this token's account."
            }
        }
        return {
            ok: false,
            known: false,
            checking: true,
            need: need,
            needDisplay: needDisplay,
            feeDisplay: feeDisplay,
            have: "",
            haveDisplay: "",
            shortBy: "0",
            shortByDisplay: lezText("0", decimals),
            line: "Checking this token's account balance for the create fee (about " + feeDisplay + ", reserves " + needDisplay + ")…"
        }
    }
    var have = String(payerAccount.balance)
    var haveDisplay = lezText(have, decimals)
    var acctLabel = short(payerAccount.base58 || base58Of(payerAccount.id || ""))
    if (above(need, have)) {
        var shortBy = subBig(need, have)
        var shortByDisplay = lezText(shortBy, decimals)
        if (signer === "names") {
            return {
                ok: true,
                known: true,
                checking: false,
                need: need,
                needDisplay: needDisplay,
                feeDisplay: feeDisplay,
                have: have,
                haveDisplay: haveDisplay,
                shortBy: shortBy,
                shortByDisplay: shortByDisplay,
                line: "Create fee (about " + feeDisplay + ") is paid by " + acctLabel + " (holds " + haveDisplay + "); Names Wallet checks the exact fee before you approve."
            }
        }
        return {
            ok: false,
            known: true,
            checking: false,
            need: need,
            needDisplay: needDisplay,
            feeDisplay: feeDisplay,
            have: have,
            haveDisplay: haveDisplay,
            shortBy: shortBy,
            shortByDisplay: shortByDisplay,
            line: "This token's account (" + acctLabel + ") pays the create fee (about " + feeDisplay + ", reserves " + needDisplay + ") and holds " + haveDisplay + ". Move at least " + shortByDisplay + " to it first."
        }
    }
    return {
        ok: true,
        known: true,
        checking: false,
        need: need,
        needDisplay: needDisplay,
        feeDisplay: feeDisplay,
        have: have,
        haveDisplay: haveDisplay,
        shortBy: "0",
        shortByDisplay: lezText("0", decimals),
        line: "Create fee is paid by this token's account (" + acctLabel + "): about " + feeDisplay + ", holds " + haveDisplay + "."
    }
}

/// Unsigned decimal subtraction `a - b` (clamped at 0) for big base-unit strings.
function subBig(a, b) {
    if (!above(a, b)) return "0"
    if (typeof BigInt !== "undefined") return (BigInt(a) - BigInt(b)).toString()
    var x = String(a).replace(/^0+/, "") || "0"
    var y = String(b).replace(/^0+/, "") || "0"
    var out = []
    var borrow = 0
    for (var i = 0; i < x.length; i++) {
        var dx = x.charCodeAt(x.length - 1 - i) - 48 - borrow
        var dy = i < y.length ? y.charCodeAt(y.length - 1 - i) - 48 : 0
        if (dx < dy) { dx += 10; borrow = 1 } else borrow = 0
        out.push(dx - dy)
    }
    while (out.length > 1 && out[out.length - 1] === 0) out.pop()
    return out.reverse().join("")
}

/// Status and blocking decision when paying out a selected token (same rule on all wallets:
/// Vest `Create` spends from an ordinary account holding the token; if tokens sit only in the
/// payer's fixed ATA account, shows a plain line saying to move them to an ordinary token account
/// first. In Names Wallet mode when `holdingsLoaded === false`, does not falsely block custom
/// tokens — `create_call` verifies on chain).
export function tokenPayerStatus(tokenChoice, signer, amountBase, tranchesBase, payerAccount, sponsorDepositBase, decimals, holdingsLoaded) {
    if (!tokenChoice) return { ok: true, line: "", receiveAddressHint: false, needsAddToken: false, shortFee: false }
    if (signer !== "wallet" && holdingsLoaded === false) {
        return {
            ok: true,
            checking: false,
            line: "",
            receiveAddressHint: false,
            needsAddToken: false,
            shortFee: false
        }
    }
    var name = tokenNameOf(tokenChoice) || short(tokenChoice.definition || "")
    var needTok = tranchesBase && tranchesBase.length
        ? sumAmounts(tranchesBase.map(function(t) { return String(t || "0") }))
        : String(amountBase || "0")
    var holdingShort = !tokenChoice.hasHolding || (above(needTok, "0") && above(needTok, String(tokenChoice.balance || "0")))
    if (!tokenChoice.hasHolding && tokenChoice.hasAtaHolding) {
        return {
            ok: false,
            line: fixedAccountPayerLine(name, tokenChoice.ataAccountBase58, signer),
            receiveAddressHint: true,
            needsAddToken: false,
            shortFee: false
        }
    }
    if (signer !== "wallet" && holdingShort) {
        return {
            ok: false,
            line: fixedAccountPayerLine(name, tokenChoice.ataAccountBase58, signer),
            receiveAddressHint: true,
            needsAddToken: false,
            shortFee: false
        }
    }
    if (signer === "wallet" && !tokenChoice.hasHolding) {
        return {
            ok: false,
            line: "No ordinary account in this wallet holds " + name + " yet. Move " + name + " to an ordinary public account first, then create.",
            receiveAddressHint: false,
            needsAddToken: false,
            shortFee: false
        }
    }
    if (above(needTok, "0") && above(needTok, String(tokenChoice.balance || "0"))) {
        if (tokenChoice.hasAtaHolding && above(String(tokenChoice.ataBalance || "0"), "0")) {
            return {
                ok: false,
                line: fixedAccountPayerLine(name, tokenChoice.ataAccountBase58, signer),
                receiveAddressHint: true,
                needsAddToken: false,
                shortFee: false
            }
        }
        var info = tokenInfo(tokenChoice)
        return {
            ok: false,
            line: shortOfTokenFunds(tokenChoice.balance, amountBase, tranchesBase, tokenUnit(info), info.decimals),
            receiveAddressHint: false,
            needsAddToken: false,
            shortFee: false
        }
    }
    var feeCheck = tokenCreateFeeCheck(payerAccount, sponsorDepositBase, decimals, signer)
    if (!feeCheck.ok) {
        return {
            ok: false,
            checking: !!feeCheck.checking,
            line: feeCheck.line,
            receiveAddressHint: false,
            needsAddToken: false,
            shortFee: !feeCheck.checking,
            feeCheck: feeCheck
        }
    }
    return {
        ok: true,
        checking: false,
        line: feeCheck.line,
        receiveAddressHint: false,
        needsAddToken: false,
        shortFee: false,
        feeCheck: feeCheck
    }
}

/// Plain line shown in the Add token / Set up account sheet when no signer is connected.
export const NO_SIGNER_TOKEN_SETUP_LINE = "A signer is needed to set up a token account. Connect Names Wallet or use a LEZ wallet folder."

/// Format the one-action Add token confirmation view from `token_setup_plan` reply (single-step
/// fixed ATA creation on both wallet-folder and Names Wallet modes).
export function addTokenPlanView(plan, decimals, hasSigner) {
    var p = plan || {}
    var info = tokenInfo(p)
    var label = info.name || short(p.definition || "")
    var full = tokenFullLine(info.name, p.definition || "")
    var supply = p.total_supply_display || (p.total_supply ? formatAmount(p.total_supply, p) : "")
    var acct = String(p.account || "").trim()
    var isNames = p.signer === "names"
    var isAta = p.is_ata !== false
    var addressLabel = isAta ? "Fixed address" : ("Your " + label + " account")
    var copyAddressLabel = isAta ? "Copy fixed address" : "Copy address"
    var copiedAddressLabel = isAta ? "Fixed address" : "Address"
    if (p.ready === true) {
        return {
            title: label + " is ready",
            tokenLine: full,
            tokenId: String(p.definition || ""),
            fixedAddress: acct,
            isAta: isAta,
            addressLabel: addressLabel,
            copyAddressLabel: copyAddressLabel,
            copiedAddressLabel: copiedAddressLabel,
            supplyLine: supply,
            stepsLine: "Your wallet already has an account for " + label + (acct ? " (" + short(acct) + ")" : "") + ".",
            feeLine: "",
            shortfallLine: "",
            canProceed: !p.already_added,
            buttonLabel: p.already_added ? "Already added" : "Remember " + label,
            isNames: isNames,
            alreadyReady: true
        }
    }
    var hasPositiveFee = above(String(p.setup_fee || "0"), "0")
        || above(String(p.setup_reserve || "0"), "0")
        || /[1-9]/.test(String(p.setup_fee_display || ""))
        || /[1-9]/.test(String(p.setup_reserve_display || ""))
    var noSigner = hasSigner === false
        || p.no_signer === true
        || (isNames && !p.owner && !p.setup && !hasPositiveFee)
    if (noSigner) {
        return {
            title: "Set up your account for " + label,
            tokenLine: full,
            tokenId: String(p.definition || ""),
            fixedAddress: acct,
            isAta: true,
            addressLabel: "Fixed address",
            copyAddressLabel: "Copy fixed address",
            copiedAddressLabel: "Fixed address",
            supplyLine: supply,
            stepsLine: NO_SIGNER_TOKEN_SETUP_LINE,
            feeLine: "",
            shortfallLine: "",
            canProceed: false,
            buttonLabel: "Set up your account for " + label,
            isNames: isNames,
            alreadyReady: false
        }
    }
    var feeDisp = p.setup_fee_display || lezText(p.setup_fee || "0", decimals)
    var resDisp = p.setup_reserve_display || lezText(p.setup_reserve || "0", decimals)
    var hasPayer = !!(p.fee_payer && String(p.fee_payer).trim() !== "")
    if (!isNames && !hasPayer) {
        return {
            title: "Set up your account for " + label,
            tokenLine: full,
            tokenId: String(p.definition || ""),
            fixedAddress: acct,
            isAta: true,
            addressLabel: "Fixed address",
            copyAddressLabel: "Copy fixed address",
            copiedAddressLabel: "Fixed address",
            supplyLine: supply,
            stepsLine: hasPositiveFee
                ? ("Setting up your fixed " + label + " account needs a public account in this wallet folder with at least " + resDisp + ".")
                : ("Setting up your fixed " + label + " account needs a public account with LEZ in this wallet folder."),
            feeLine: "",
            shortfallLine: hasPositiveFee
                ? ("No account in this wallet folder has enough LEZ for the set-up fee (" + resDisp + ").")
                : "No public account in this wallet folder has enough LEZ for the set-up fee.",
            canProceed: false,
            buttonLabel: "Set up your account for " + label,
            isNames: false,
            alreadyReady: false
        }
    }
    var stepsLine = "Creates your fixed " + label + " account" + (acct ? " (" + short(acct) + ")" : "") + " in 1 transaction so you can receive " + label + " claims."
    var simulated = p.fee_simulated === true
    var feeLine = !hasPositiveFee
        ? ""
        : (isNames
            ? "Estimated network fee: about " + feeDisp + " (reserves " + resDisp + "; confirmed in Names Wallet)."
            : (simulated
                ? ("Network fee: " + (resDisp !== "" && resDisp !== feeDisp
                    ? (feeDisp + " now (at most " + resDisp + " if the network fee rises before it is included)")
                    : (feeDisp + " now (may change if the network fee moves before it is included)"))
                    + ", paid from " + short(p.fee_payer || "") + " (holds " + (p.fee_payer_balance_display || "") + ").")
                : ("Network fee: about " + feeDisp + " (reserves " + resDisp + "), paid from " + short(p.fee_payer || "") + " (holds " + (p.fee_payer_balance_display || "") + ").")))
    var shortfallLine = (!isNames && p.covered === false)
        ? "Needs at least " + (p.short_by_display || "") + " more LEZ in " + short(p.fee_payer || "") + " (holds " + (p.fee_payer_balance_display || "") + ", needs " + resDisp + ")."
        : (p.revert_reason ? "Simulation reverted: " + clean(p.revert_reason) : "")
    return {
        title: "Set up your account for " + label,
        tokenLine: full,
        tokenId: String(p.definition || ""),
        fixedAddress: acct,
        isAta: true,
        addressLabel: "Fixed address",
        copyAddressLabel: "Copy fixed address",
        copiedAddressLabel: "Fixed address",
        supplyLine: supply,
        stepsLine: stepsLine,
        feeLine: feeLine,
        shortfallLine: shortfallLine,
        canProceed: isNames ? true : p.covered !== false,
        buttonLabel: "Set up your account for " + label,
        isNames: isNames,
        alreadyReady: false
    }
}

/// Why `text` isn't a valid custom token definition address, or "".
export function tokenAddressProblem(text) {
    var t = String(text == null ? "" : text).trim()
    if (t === "") return "Enter the token's definition address."
    if (isNative(t)) return "That is LEZ, not another token's definition address. Choose LEZ above."
    if (/^(Public|Private)\//.test(t)) return "Enter the token's definition address without a Public/ or Private/ prefix."
    var k = accountKind(t)
    if (k === "hex" || k === "base58") return ""
    return "Enter a valid token definition address."
}

/// Helper line under the custom token definition address field.
/// R6-5: `check` is the typed token's check (tokenCheckResult); when it refused the token the red
/// refusal above says it all, so this line says nothing.
export function customTokenStatus(text, creatorHoldings, holdingsLoaded, check) {
    var problem = tokenAddressProblem(text)
    if (problem !== "") return problem
    if (tokenCheckProblem(check, text) !== "") return ""
    var found = findHolding(creatorHoldings, text)
    if (found) {
        var shown = found.balance_display || tokenAmountOf(found.balance, found)
        return "Paying account holds " + shown + "."
    }
    if (holdingsLoaded)
        return "This paying account doesn't show a holding of that token yet. Vest checks again before sending."
    return "Token definition address looks valid."
}

/// Why `text` isn't a valid positive token amount, or "". `decimals` (Vest 0.10.3): the token's
/// decimals; a listed token is typed in whole tokens ("1.5" of TKNA), never with more decimals
/// than it has. 0 or left out: base units, whole numbers only.
export function tokenAmountProblem(text, what, unit, decimals) {
    var d = decimalsOf(decimals)
    if (toBase(text, d) !== "") return ""
    var label = what || "Amount"
    var u = clean(unit || "").trim()
    if (!u || u.toUpperCase() === TOKEN) u = "base units"
    var raw = String(text == null ? "" : text).trim()
    if (raw === "") return label + ": enter how many " + u + "."
    var point = raw.indexOf(".")
    var whole0 = point < 0 ? raw : raw.slice(0, point)
    var commas0 = whole0.indexOf(",") < 0 || /^\d{1,3}(,\d{3})+$/.test(whole0)
    if (d > 0) {
        if (/^\d+,\d{1,2}$/.test(raw) || (point >= 0 && raw.slice(point).indexOf(",") >= 0))
            return label + ": use a dot for decimals (1.5, not 1,5)."
        var m = commas0 ? /^(\d*)(?:\.(\d*))?$/.exec(raw.replace(/,/g, "")) : null
        if (m && (m[1] !== "" || (m[2] || "") !== "")) {
            if ((m[2] || "").length > d)
                return label + ": " + u + " has at most " + d + " decimal places. Use fewer digits after the dot."
            return label + " must be more than 0 " + u + "."
        }
        return label + ": enter an amount of " + u + ", for example 1.5."
    }
    if (point >= 0 && commas0 && raw.slice(point).indexOf(",") < 0) {
        var s0 = raw.replace(/,/g, "")
        var m0 = /^(\d*)\.(\d*)$/.exec(s0)
        if (m0 && (m0[1] !== "" || m0[2] !== "")) {
            if (/^0*$/.test(m0[1]) && /^0*$/.test(m0[2])) return label + " must be more than 0 " + u + "."
            return "Token amounts come in whole units: 1000, not 0.5."
        }
    }
    if (/^\d+,\d{1,2}$/.test(raw)) return "Token amounts come in whole units: 1000, not 0.5."
    if (point < 0 && commas0 && /^0+$/.test(raw.replace(/,/g, ""))) return label + " must be more than 0 " + u + "."
    return "Enter a whole number of " + u + ", for example 1000."
}

/// "" when the paying account's token holding covers the schedule, else what to say.
export function shortOfTokenFunds(balance, amount, tranches, unit, decimals) {
    if (balance === null || balance === undefined || balance === "") return ""
    var need = tranches && tranches.length ? sumAmounts(tranches.map(function(t) { return String(t || "0") })) : String(amount || "0")
    if (!above(need, String(balance))) return ""
    var u = clean(unit || "").trim()
    if (!u || u.toUpperCase() === TOKEN) u = "base units"
    return "This schedule needs " + tokenAmountText(need, u, decimals) + ", and the paying account holds " + tokenAmountText(String(balance), u, decimals) + ". Lower the amount, or add more " + u + " to the account first."
}

/// Plain hint explaining the measured claim cost when sponsoring private token claims.
export function sponsorHint(decimals) {
    var measured = lezText(MEASURED_TOKEN_PRIVATE_CLAIM_FEE, decimals)
    return "A private token claim costs about " + measured + " on testnet. Size the deposit for how many claims you want to cover; anything unused comes back to you when the schedule ends."
}

/// Validate sponsor deposit and per-claim LEZ inputs when sponsorship is turned on.
export function sponsorProblem(depositText, perClaimText, decimals) {
    var depErr = amountProblem(depositText, "Float deposit", decimals)
    if (depErr !== "") return depErr
    var perErr = amountProblem(perClaimText, "Per-claim amount", decimals)
    if (perErr !== "") return perErr
    var dep = toBase(depositText, decimals)
    var per = toBase(perClaimText, decimals)
    if (above(per, dep))
        return "Per-claim amount (" + lezText(per, decimals) + ") can't be more than the float deposit (" + lezText(dep, decimals) + ")."
    return ""
}

/// "" when the paying account's LEZ covers the sponsor float deposit, else what to say.
export function shortOfSponsorFunds(lezBalance, depositBase, decimals) {
    if (lezBalance === null || lezBalance === undefined || lezBalance === "") return ""
    var need = String(depositBase || "0")
    if (!above(need, String(lezBalance))) return ""
    return "Sponsoring claim fees needs " + lezText(need, decimals) + ", and the paying account holds " + lezText(String(lezBalance), decimals) + ". Lower the float deposit, or add LEZ to the paying account first."
}

/// The words Names Wallet shows for a create: the LNS name the person typed, with the address
/// and the short schedule code when known.
export function createSummary(built, typed) {
    var name = String(typed == null ? "" : typed).trim()
    var base = String((built && built.summary) || "")
    if (name === "" || accountKind(name) !== "name") return base
    var code = scheduleCodeShort(built && built.schedule_address)
    var codePart = code ? " (" + code + ")" : ""
    var floatPart = built && built.sponsor_deposit_display
        ? ", plus " + built.sponsor_deposit_display + " fee float"
        : ""
    return "Create a Vest schedule" + codePart + ": " + ((built && built.amount_display) || "") + " from this account, to " + clean(name) + (built && built.beneficiary_base58 ? " (" + short(built.beneficiary_base58) + ")" : "") + floatPart
}

/// Vest 0.10.2 (vt2 item 4): the code names an account that isn't a schedule (another kind of
/// account, so the module's decode fails: "backend data is corrupt: not a vesting schedule: …").
export const NOT_A_VEST_SCHEDULE = "That code isn't a Vest schedule (it's another kind of account). Check the code and paste it again."

/// Whether Add schedule's error is the module's decode failure for another kind of account (its
/// raw words go to the console only).
export function importWrongKind(error) {
    return /not a vesting schedule|unexpected variant tag/i.test(String(error || ""))
}

/// What to say when Add schedule was given something that isn't a schedule.
export function importProblem(typed, error) {
    var t = String(typed == null ? "" : typed).trim()
    var e = String(error || "")
    if (importWrongKind(e)) return NOT_A_VEST_SCHEDULE
    if (/is not a schedule of this Vest program/.test(e))
        return accountKind(t) === "name"
            ? clean(t) + " is a person's LNS name, not a schedule. Ask them for the schedule code (Vest shows it after they create it) and paste that here."
            : "That address isn't a Vest schedule. Ask the person paying you for the schedule code (Vest shows it after they create it) and paste that here."
    return e
}

/// The receipt shown after a create: what was made, between whom, on what plan, and the proof.
/// `r`: {id, amountDisplay, kind, start, cliff, end, cancelable, transferable, fromAddr, fromName,
/// toAddr, toName, tx, code}. Returns {title, rows: [{key, value, addr?}], share}.
export function receiptOf(r) {
    r = r || {}
    var kinds = { "linear": "Evenly", "cliff-linear": "Cliff, then evenly", "milestone": "Milestones" }
    var plan = (kinds[r.kind] || "Evenly") + (r.kind === "milestone" ? "" :
        ", from " + dateTimeText(r.start) + (r.kind === "cliff-linear" && r.cliff > 0 ? ", cliff " + dateTimeText(r.cliff) : "") + " to " + dateTimeText(r.end))
    var rows = [
        { key: "Amount", value: r.amountDisplay || "" }
    ]
    if (r.tokenAddr) {
        rows.push({
            key: "Token",
            value: tokenFullLine(r.tokenName, r.tokenAddr),
            addr: r.tokenAddr,
            fullShown: true
        })
    }
    if (r.sponsorDepositDisplay) {
        rows.push({
            key: "Claim fee float",
            value: r.sponsorDepositDisplay + (r.sponsorPerClaimDisplay ? " (" + r.sponsorPerClaimDisplay + " per private claim)" : "")
        })
    }
    rows.push(
        { key: "From", value: r.fromName ? clean(r.fromName) : short(r.fromAddr || ""), addr: r.fromAddr || "" },
        { key: "Receives", value: r.toName ? clean(r.toName) : short(r.toAddr || ""), addr: r.toAddr || "" },
        { key: "Plan", value: plan },
        { key: "Rules", value: (r.cancelable ? "You can cancel it" : "Permanent: nobody can cancel it") + " · " + (r.transferable ? "they can hand it on" : "they can't hand it on") },
        { key: "Transaction", value: r.tx ? short(r.tx) : "sent", addr: r.tx || "" },
        { key: "Schedule code", value: r.code ? short(r.code) : "", addr: r.code || "" }
    )
    var baseShare = "It shows up in their Vest by itself, under Unvested or Claimable. If it doesn't, send them the schedule code (Copy schedule code, below): they add it under Unvested."
    var share = r.tokenAddr ? TOKEN_SHARE_HINT + " " + baseShare : baseShare
    var shareCode = scheduleShareCode(r.code || "", r.tokenAddr || "")
    return { title: "Schedule " + (r.id !== undefined && r.id !== "" ? r.id + " " : "") + "created", rows: rows, share: share, shareCode: shareCode }
}

/// What a Names write is called in its status line ("the cancel"), from the view's step name.
export function writeWhat(what) {
    var kind = String(what || "").split(":")[0]
    var words = { create: "the new schedule", cancel: "the cancel", irrevocable: "making it permanent", signal: "the milestone", transfer: "the transfer" }
    return words[kind] || "the request"
}

/// The full guide (the repository's user guide).
export const GUIDE_URL = "https://github.com/jefdiesel/vest/blob/main/docs/USER-GUIDE.md"

/// Why paying out needs a wallet folder for now (Names Wallet's program calls can't carry it).
export const NAMES_CANT_PAY = "Names Wallet can approve claims, but a new schedule, a cancel or a milestone needs Names Wallet 0.18 or later: those also read the network's clock in the same step. Update Names Wallet, then come back. You can still read how it works below."

// ── Schedules paying you: the menu ──────────────────────────────────────────────────────

/// The left menu, in order.
export const MENU = [
    { key: "claimable", label: "Claimable" },
    { key: "unvested", label: "Unvested" },
    { key: "pay", label: "Paying out" },
    { key: "settings", label: "Settings" }
]

/// Where a schedule paying you belongs: "claimable" (something to claim now, or a claim for it
/// is still in flight / waiting for 6-block finality), "closed" (all claimed, or cancelled with
/// nothing left) or "unvested" (nothing now, more to come). The same words as the module's incoming().
export function receiveCategory(s, pending) {
    s = s || {}
    if (hasPendingClaimForSchedule(s, pending)) return "claimable"
    if (above(s.claimable || "0", "0")) return "claimable"
    if (s.cancelled || isFullyClaimed(s)) return "closed"
    return "unvested"
}

/// The schedules paying you that are in `category`.
export function paying(schedules, category, pending) {
    return (schedules || []).filter(function(s) { return s && s.mine && s.mine.beneficiary && receiveCategory(s, pending) === category })
}

/// The menu with a count badge on Claimable and Unvested: `[{key, label, count}]` (count -1: none).
export function menuItems(schedules) {
    return MENU.map(function(m) {
        var n = m.key === "claimable" || m.key === "unvested" ? paying(schedules, m.key).length : -1
        return { key: m.key, label: m.label, count: n }
    })
}

/// The first time more can be claimed (ms), or 0 when no date says so (milestones). The
/// module's `next_unlock` when it gave one; otherwise the start or the cliff still ahead.
export function nextClaimAt(s, now) {
    s = s || {}
    if (s.next_unlock !== undefined && s.next_unlock !== null) return num(s.next_unlock)
    if (s.kind === "milestone" || s.cancelled) return 0
    if (s.kind === "cliff-linear" && cmpDec(now, s.cliff) < 0) return num(s.cliff)
    if (cmpDec(now, s.start) < 0) return num(s.start)
    return 0
}

/// "Nothing to claim until Tue 1 Dec 2026 · 09:00 (your time)." for a schedule with nothing claimable yet.
export function untilLine(s, now, iDecide) {
    s = s || {}
    if (s.kind === "milestone") {
        var mine = iDecide === undefined ? iDecideMilestone(s) : !!iDecide
        if (mine) {
            var m = nextMilestoneIndex(s)
            if (m.index < m.total) return "You say when milestone " + (m.index + 1) + " is reached: press Unlock milestones below."
            return "You say when the next milestone is reached: press Unlock milestones below."
        }
        return "Nothing to claim until the creator says the next milestone is reached."
    }
    var at = nextClaimAt(s, now)
    return at > 0 ? "Nothing to claim until " + dateTimeText(at) + "." : "Nothing to claim yet."
}

/// Who pays: their LNS name when known, else the short address.
export function fromName(s, names) {
    s = s || {}
    return nameOf(s.creator, names) || short(base58Of(s.creator || ""))
}

/// An Unvested row: "Schedule 3 · VuETD2…V8Ji · 1,000 LEZ from alice" and "until 2026-12-01".
export function unvestedRow(s, names, now) {
    s = s || {}
    var at = nextClaimAt(s, now)
    return {
        label: scheduleHeading(s) + " · " + scheduleAmountLabel(s) + " from " + fromName(s, names),
        detail: s.kind === "milestone" ? "at the next milestone" : at > 0 ? "until " + dateText(at) : "soon"
    }
}

/// Where the CURRENT deployment's scan stands: {at, tip, known, pending, done}.
/// Never switches to an earlier deployment's block/count (earlier deployments have their own
/// smaller status line via `earlierScanLine`).
function scanProgress(scan) {
    var s = scan || {}
    var blockOf = function(p) { var b = p.to_block === null || p.to_block === undefined ? p.from_block : p.to_block; return b === undefined ? null : b }
    var at = blockOf(s)
    var tip = s.tip
    var earlierList = Array.isArray(s.earlier) ? s.earlier : []
    var earlierKnown = 0
    var earlierPending = 0
    for (var i = 0; i < earlierList.length; i++) {
        var e = earlierList[i]
        if (!e) continue
        earlierKnown += Math.max(0, Number(e.known) || 0)
        earlierPending += Math.max(0, Number(e.pending) || 0)
    }
    var known = s.own_known !== undefined && s.own_known !== null
        ? Math.max(0, Number(s.own_known) || 0)
        : Math.max(0, (Number(s.known) || 0) - earlierKnown)
    var pending = s.own_pending !== undefined && s.own_pending !== null
        ? Math.max(0, Number(s.own_pending) || 0)
        : Math.max(0, (Number(s.pending) || 0) - earlierPending)
    var ownDone = s.own_done !== undefined && s.own_done !== null
        ? !!s.own_done
        : (!!s.done || (!!tip && at !== null && Number(at) >= Number(tip) && pending === 0))
    return { at: at, tip: tip, known: known, pending: pending, done: ownDone }
}

function scanWords(lead, scan) {
    var p = scanProgress(scan)
    if (p.at === null || !p.tip) return lead + "…"
    return "Up to block " + grouped(String(p.at)) + " of " + grouped(String(p.tip))
        + " · " + grouped(String(p.known)) + " found"
        + (p.pending > 0 ? ", " + grouped(String(p.pending)) + " still loading" : "")
}

/// The quiet headline progress line while Vest reads the chain: always reports the CURRENT
/// deployment's progress and count ("Up to block N of M · K found[, P still loading]").
/// "" once everything (current and any earlier deployments) is done.
export function scanLine(scan) {
    if (!scan || scan.done) return ""
    return scanWords("Looking for schedules on the chain", scan)
}

/// Second, smaller status line for an earlier deployment, shown ONLY while an earlier deployment
/// is still scanning (`e.done === false`). "" once earlier deployments finish or when none exist.
export function earlierScanLine(scan) {
    if (!scan || scan.done) return ""
    var later = (scan.earlier || []).filter(function(e) { return e && e.done === false })
    if (!later.length) return ""
    var e = later[0]
    var at = e.to_block === null || e.to_block === undefined ? e.from_block : e.to_block
    var tip = scan.tip
    if (at === null || at === undefined || !tip)
        return "Earlier Vest: looking for schedules on the chain…"
    var known = Math.max(0, Number(e.known) || 0)
    var pending = Math.max(0, Number(e.pending) || 0)
    return "Earlier Vest: up to block " + grouped(String(at)) + " of " + grouped(String(tip))
        + " · " + grouped(String(known)) + " found"
        + (pending > 0 ? ", " + grouped(String(pending)) + " still loading" : "")
}

/// Scan progress line for the header, keeping the last seen numbers (`scanSeen`) across
/// signer switches (e.g. "Stop using this folder") so it never regresses to bare
/// "Looking for schedules on the chain…" with no numbers.
export function scanStatusLine(scan, scanSeen, scanBusy, scanDone) {
    if (scan) return scanLine(scan)
    if (scanDone) return ""
    if (scanSeen && scanSeen.tip) return scanLine(Object.assign({}, scanSeen, { done: false }))
    return scanBusy ? "Looking for schedules on the chain…" : ""
}

/// Earlier-deployment status line for the header (second, smaller line), keeping last seen
/// numbers while still scanning and returning "" once done or when no earlier deployment scans.
export function earlierScanStatusLine(scan, scanSeen, scanDone) {
    if (scan) return earlierScanLine(scan)
    if (scanDone) return ""
    if (scanSeen && scanSeen.tip) return earlierScanLine(Object.assign({}, scanSeen, { done: false }))
    return ""
}

/// R6-8: the card on Claimable or Unvested while the first scan of this connection still runs.
export function scanWaitLine(scan) {
    return scanWords("Still looking for schedules on the chain", scan)
}

/// Whether a `discover` error is `-32008` / "Response is too big" (handled by shrinking the
/// block range; never shown as a red error line).
export function isResponseTooBigError(err) {
    var text = String(err || "").toLowerCase()
    return text.indexOf("-32008") >= 0
        || text.indexOf("response is too big") >= 0
        || text.indexOf("too big") >= 0
        || text.indexOf("too large") >= 0
}

/// Whether a scan error should show the problem line: never for `-32008` / oversized ranges,
/// and only after the network has been unreachable for more than 60 seconds.
export function shouldShowScanProblem(err, firstFailureAt, nowMs) {
    if (!err || isResponseTooBigError(err)) return false
    var first = Number(firstFailureAt) || 0
    var now = Number(nowMs) || 0
    return first > 0 && (now - first) >= 60000
}

function normalizeAccountKey(id) {
    var s = String(id == null ? "" : id).trim()
    if (!s) return ""
    s = s.replace(/^(Public|Private)\//, "")
    return base58Of(s)
}

/// Keep refreshed wallet accounts in their previously established order so `"Acting for …"`
/// never jumps by itself across background account refreshes. Still-present accounts stay in
/// their previous positions (with updated fields); newly added accounts are appended at the end.
export function stabilizeAccountOrder(prevAccounts, nextAccounts) {
    var next = Array.isArray(nextAccounts) ? nextAccounts.slice() : []
    var prev = Array.isArray(prevAccounts) ? prevAccounts : []
    if (!prev.length || !next.length) return next
    var byKey = {}
    var unkeyed = []
    for (var i = 0; i < next.length; i++) {
        var a = next[i]
        if (!a) continue
        var k = normalizeAccountKey(a.base58 || a.id || a.account || "")
        if (k) byKey[k] = a
        else unkeyed.push(a)
    }
    var out = []
    var used = {}
    for (var j = 0; j < prev.length; j++) {
        var p = prev[j]
        if (!p) continue
        var pk = normalizeAccountKey(p.base58 || p.id || p.account || "")
        if (pk && byKey[pk] && !used[pk]) {
            out.push(byKey[pk])
            used[pk] = true
        }
    }
    for (var n = 0; n < next.length; n++) {
        var b = next[n]
        if (!b) continue
        var nk = normalizeAccountKey(b.base58 || b.id || b.account || "")
        if (nk && !used[nk]) {
            out.push(b)
            used[nk] = true
        }
    }
    return out.concat(unkeyed)
}

/// R6-8 / Job L: "Acting for alice · 3jXk…9aBc" — the accounts Vest reads and claims for
/// (`accounts` rows: {id, base58, name, private}). "" when there are none.
/// When `preferred` (string or array of account ids/addresses) is supplied, names the first
/// matching public account (the wallet's chosen/default account) first.
export function actingForLine(accounts, names, preferred) {
    var entries = [], privateCount = 0
    ;(accounts || []).forEach(function(a) {
        if (!a) return
        if (a["private"] === true || a.account_kind === "private" || String(a.account || "").indexOf("Private/") === 0) {
            privateCount += 1
            return
        }
        var id = a.id || a.base58 || a.account || ""
        if (!id) return
        var label = a.name ? clean(a.name) + " · " + short(a.base58 || base58Of(id)) : labelled(id, names)
        var key = normalizeAccountKey(a.base58 || a.id || a.account || "")
        entries.push({ label: label, key: key })
    })
    if (!entries.length && !privateCount) return ""
    var prefList = Array.isArray(preferred) ? preferred : (preferred ? [preferred] : [])
    for (var p = 0; p < prefList.length; p++) {
        var want = normalizeAccountKey(prefList[p])
        if (!want) continue
        var foundIdx = -1
        for (var i = 0; i < entries.length; i++) {
            if (entries[i].key === want) { foundIdx = i; break }
        }
        if (foundIdx > 0) {
            var chosen = entries.splice(foundIdx, 1)[0]
            entries.unshift(chosen)
            break
        }
        if (foundIdx === 0) break
    }
    var shown = entries.map(function(e) { return e.label })
    var parts = shown.slice(0, 1)
    var more = shown.length - parts.length
    if (more > 0) parts.push(more + " more")
    if (privateCount > 0) parts.push(privateCount + " private account" + (privateCount === 1 ? "" : "s"))
    var text = parts.length === 1 ? parts[0] : parts.slice(0, -1).join(", ") + " and " + parts[parts.length - 1]
    return "Acting for " + text
}

/// R6-7: whether "Don't claim" is offered on the claim sheet: not while the claim is being sent or
/// a private request is running or sent (`request`: the Names Wallet request, or null).
export function claimCancelShown(workingOn, request) {
    // A token holding set-up is a request in Names Wallet too: "Withdraw the request" takes it
    // back; "Don't claim" would leave it approvable and say nothing was sent.
    if (workingOn === "claim" || workingOn === "setup") return false
    return !(request && (request.state === "running" || request.state === "sent"))
}

/// R6-7: whether "Withdraw the request" is offered: only when "Don't claim" isn't (both would
/// withdraw), and only while Names Wallet can still take the request back.
export function claimWithdrawShown(workingOn, request, isPrivate) {
    if (!request || claimCancelShown(workingOn, request)) return false
    return isPrivate ? privateCanWithdraw(request) : request.state === "pending"
}

function fromPeople(found, names) {
    var from = []
    found.forEach(function(f) {
        var who = nameOf(f.creator, names) || short(base58Of(f.creator || ""))
        if (from.indexOf(who) < 0) from.push(who)
    })
    var people = from.length === 1 ? from[0]
        : from.length <= 3 ? from.slice(0, -1).join(", ") + " and " + from[from.length - 1]
        : from.slice(0, 2).join(", ") + " and " + (from.length - 2) + " others"
    return clean(people)
}

/// "New: 1 schedule from alice" for the schedules a scan just found (`[{creator, earlier}]`,
/// hex). Schedules of the earlier deployment are not new: the first scan after the update finds
/// the ones the person already had there, so they are "Found 12 earlier schedules from bob"
/// (journey round vt1, item 8).
export function newLine(found, names) {
    found = (found || []).filter(function(f) { return !!f })
    if (!found.length) return ""
    var fresh = found.filter(function(f) { return f.earlier !== true })
    var older = found.filter(function(f) { return f.earlier === true })
    var parts = []
    if (fresh.length) {
        var freshNum = fresh.length === 1 ? scheduleNumber(fresh[0]) : ""
        if (freshNum !== "" && freshNum !== undefined && freshNum !== null) {
            var freshRef = scheduleRef(fresh[0]) || String(freshNum)
            parts.push("New: schedule " + freshRef + " from " + fromPeople(fresh, names))
        } else {
            parts.push("New: " + fresh.length + " schedule" + (fresh.length === 1 ? "" : "s") + " from " + fromPeople(fresh, names))
        }
    }
    if (older.length) {
        var olderNum = older.length === 1 ? scheduleNumber(older[0]) : ""
        if (olderNum !== "" && olderNum !== undefined && olderNum !== null) {
            var olderRef = scheduleRef(older[0]) || String(olderNum)
            parts.push("Found earlier schedule " + olderRef + " from " + fromPeople(older, names))
        } else {
            parts.push("Found " + older.length + " earlier schedule" + (older.length === 1 ? "" : "s") + " from " + fromPeople(older, names))
        }
    }
    return parts.join(" · ")
}

/// Whether a `discover` reply changed or added any schedule involving the wallet's accounts.
export function scanHasChanges(r) {
    return !!(r && (r.changed || (r.found && r.found.length)))
}

/// Whether a `discover` reply should trigger a `list` reload into the view:
/// - Always when `scanHasChanges(r)` reports new or updated schedules, OR
/// - When the view currently shows 0 schedules while the scan knows schedules that belong in the
///   view (`incoming > 0`, or read-only mode with canonical `known > 0`), OR
/// - When no `list` reply has loaded yet for this connection (`!listLoadedOnce`) and the disk scan
///   is complete with `known > 0`.
/// Never loops when a signed-in wallet legitimately has 0 schedules (`hasSigner && incoming === 0`
/// after `listLoadedOnce === true`).
export function scanNeedsListReload(r, schedulesCount, hasSigner, listLoadedOnce) {
    if (scanHasChanges(r)) return true
    if (!r || r.ok !== true) return false
    if ((Number(schedulesCount) || 0) > 0) return false
    var known = Number(r.known) || 0
    var incoming = Number(r.incoming) || 0
    if (incoming > 0) return true
    var skipped = Array.isArray(r.skipped_non_canonical) ? r.skipped_non_canonical.length : 0
    if (!hasSigner && known > skipped) return true
    if (listLoadedOnce === true) return false
    return known > 0 && r.done === true
}

/// Whether restoring a wallet folder after an earlier `list` reply (for example, on restart when
/// the wallet folder opens on the first `list()` call) needs an immediate follow-up `list` reload:
/// true when the view is still empty, hasn't finished loading a list yet, or still holds read-only rows.
export function signerRestoredNeedsListReload(schedules, listLoadedOnce) {
    var rows = toList(schedules)
    if (rows.length === 0 || listLoadedOnce !== true) return true
    return rows.some(function(s) { return !!(s && s.read_only === true) })
}

/// Plain scan-error line without repeated "Try again in a minute." or doubled punctuation.
export function scanProblemLine(problem) {
    var reason = clean(problem).trim().replace(/\s*Try again in a minute\.?$/i, "").replace(/[.!?;:\s]+$/, "")
    return "Couldn't look for schedules on the chain just now"
        + (reason ? ": " + reason : "")
        + ". Vest tries again by itself in a minute; you can still pay out and claim meanwhile."
}

/// Whether Settings locks the Token program field (pinned by the network profile or official testnet).
export function tokenProgramLocked(info) {
    return !!(info && info.network && info.network.token_program_pinned === true)
}

/// One plain line explaining why non-canonical token schedules were hidden or skipped (never a silent drop).
export function hiddenSchedulesLine(hidden, skipped) {
    var seen = {}
    var count = 0
    var listA = hidden || []
    for (var i = 0; i < listA.length; i++) {
        var row = listA[i] || {}
        var key = String(row.address_base58 || row.address || row.id || i)
        if (!seen[key]) { seen[key] = true; count += 1 }
    }
    var listB = skipped || []
    for (var j = 0; j < listB.length; j++) {
        var addr = String(listB[j] || "")
        if (addr !== "" && !seen[addr]) { seen[addr] = true; count += 1 }
    }
    if (count === 0) return ""
    return "Hid " + count + " schedule" + (count === 1 ? "" : "s") + ": " + NON_CANONICAL_TOKEN
}

// ── 0.9.2 (round 7) ─────────────────────────────────────────────────────────────────────────

/// What a cancel moved back to the creator, read from the schedule after it landed: its
/// `refund_display` (the total less what had vested when the cancel's block landed, exactly what
/// the program refunded), or "" while the read doesn't show the cancel yet.
export function cancelRefund(s) {
    if (!s || !s.cancelled) return ""
    var r = s.refund_display
    return typeof r === "string" && r.trim() !== "" ? r.trim() : ""
}

/// The line under a cancel that landed. `refund`: what moved (cancelRefund), when read. Until
/// then `estimate`, the amount locked when Vest built the call: said as "about" for a schedule
/// that vests over time (`drifts`), since what had vested by the block is not refunded.
export function cancelResultLine(id, code, refund, estimate, drifts, tx) {
    var hasId = id !== undefined && id !== null && String(id).trim() !== ""
    var label = hasId ? (String(id).trim() + (code ? " · " + code : "")) : (code || "")
    var head = (label ? "Cancelled schedule " + label : "Cancelled the schedule") + ". "
    var txPart = tx ? " · transaction " + short(tx) : ""
    var refDisp = refund ? trimModuleDisplayAmount(refund, null) : ""
    var estDisp = estimate ? trimModuleDisplayAmount(estimate, null) : ""
    if (refDisp) return head + refDisp + " went back to the creator" + txPart + "."
    if (drifts)
        return head + "About " + estDisp + " went back to the creator (the exact refund is what was still locked when the block landed)" + txPart + "."
    return head + estDisp + " went back to the creator" + txPart + "."
}

/// The line once a sent change shows on the chain; for a cancel, with what moved back.
export function confirmedLine(kind, refund, tx) {
    var refDisp = refund ? trimModuleDisplayAmount(refund, null) : ""
    return "Confirmed on the chain"
        + (kind === "cancel" && refDisp ? ". " + refDisp + " went back to the creator" : "")
        + (tx ? " · transaction " + short(tx) : "") + "."
}

/// Re-sharing to add a private account: the public account the line above the button names
/// ("Public/<id>"). `granted`: the accounts given now ([{account}]); `prefer`: base58 ids to pick
/// first (the selected schedule's beneficiary). "" when Vest sees no public account.
/// (Not sent to Names as `account_hint`: a hinted connect gets Names' short sheet, which keeps
/// the private accounts under Details, the very choice this step is for.)
export function shareHint(granted, prefer) {
    var pub = (granted || []).map(function(a) { return String(a && a.account || "") })
        .filter(function(a) { return a.indexOf("Public/") === 0 })
    var want = (prefer || []).filter(function(b) { return !!b }).map(function(b) { return "Public/" + b })
    for (var i = 0; i < want.length; i++) if (pub.indexOf(want[i]) >= 0) return want[i]
    return pub.length ? pub[0] : ""
}

/// The line above "Share a private account": Names Wallet asks once more which accounts Vest may
/// see; the ones Vest sees now stay shared when they stay ticked. `publicCount`: public accounts
/// Vest sees now; `named`: the one to name ("Public/<id>", shareHint).
export function sharePrivateLine(publicCount, named) {
    var head = "To claim privately, share a private account with Vest. Names Wallet asks again which accounts Vest may see"
    if (publicCount > 1)
        return head + ": keep the " + publicCount + " accounts Vest sees now ticked so they stay shared, and tick a private account too."
    if (named)
        return head + ": keep your public account " + short(String(named).replace(/^Public\//, "")) + " ticked so it stays shared, and tick a private account too."
    return head + "; tick a private account there."
}

/// After a re-share: "Connected." or, when a public account Vest saw before was not ticked again,
/// a plain line saying so. `before`: the "Public/<id>" accounts given before; `after`: the
/// accounts given now ([{account}]).
export function reshareLine(before, after) {
    var now = (after || []).map(function(a) { return String(a && a.account || "") })
    var lost = (before || []).filter(function(a) { return String(a).indexOf("Public/") === 0 && now.indexOf(String(a)) < 0 })
    if (!lost.length) return "Connected."
    var what = lost.length === 1
        ? "your public account " + short(String(lost[0]).replace(/^Public\//, ""))
        : lost.length + " of the public accounts it saw before"
    var it = lost.length === 1 ? ["it wasn't", "it"] : ["they weren't", "them"]
    return "Connected. Vest no longer sees " + what + ": " + it[0] + " ticked in Names Wallet. To share " + it[1] + " again, disconnect in Settings and connect again."
}

// ── 0.9.3 (round 9) ─────────────────────────────────────────────────────────────────────────

/// C1: whether a read's answer still belongs to the connection it was asked for. `gen`: the
/// connection generation when it was asked; `current`: the generation now (bumped on every
/// disconnect); `namesConnected`: Names Wallet is connected now. An answer from before a
/// disconnect, or one arriving while disconnected, is dropped so it can't refill what the
/// disconnect cleared.
export function answerCurrent(gen, current, namesConnected) {
    return gen === current && namesConnected === true
}

/// Whether a `list` (or initial `now`) reply still belongs to the active session.
/// Drops replies from before a disconnect or wallet switch (`gen !== current`), while accepting
/// the cold-start reply that opens the chain connection before the follow-up async `settings`
/// call updates `chainOpen` (checked via `wasLoading` captured before clearing `loading`, or
/// `reply.ok === true`).
export function listAnswerCurrent(gen, current, canReadChain, wasLoading, reply) {
    if (gen !== current) return false
    if (canReadChain === true || wasLoading === true) return true
    return !!(reply && reply.ok === true)
}

/// C1: whether the steps card (which holds Connect) shows: always while disconnected (except on
/// Settings, which keeps its own Back link to it), on request, and until the guide is done.
export function guideShown(guideOpen, connected, guideDone, tab) {
    if (guideOpen) return true
    if (tab === "settings") return false
    return !connected || !guideDone
}

/// C11: whether Create can go ahead (the same test as its grey look): Names Wallet can call, a
/// token create is allowed by this Names Wallet, and a typed token isn't refused.
export function createAllowed(canCall, tokenProblem, assetMode, tokenRefusal) {
    return !!canCall && String(tokenProblem || "") === "" && (assetMode !== "custom" || String(tokenRefusal || "") === "")
}

/// The network and Vest program the measured fees in this file were read on: no figure from them
/// is shown anywhere else.
export const MEASURED_ON = { chain_id: "0404040404040404040404040404040404040404040404040404040404040404", program: "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE" }

/// The network and Vest program a fee was read on, as one key ("" when not known).
export function feeKey(network) {
    var n = network || {}
    return n.chain_id && n.program ? String(n.chain_id).toLowerCase() + "/" + String(n.program) : ""
}

/// `seen` (`{ key, claim, create: { <kind>: fee } }`, fees read this session) with one more fee.
/// Fees from another network or program are dropped.
export function rememberFee(seen, network, what, kind, fee) {
    var key = feeKey(network), f = String(fee === null || fee === undefined ? "" : fee).trim()
    if (key === "" || !/^\d+$/.test(f) || !above(f, "0")) return seen
    var old = seen && seen.key === key ? seen : { key: key, claim: "", create: {} }
    if (what === "claim") return { key: key, claim: f, create: old.create }
    var create = Object.assign({}, old.create)
    create[kind] = f
    return { key: key, claim: old.claim, create: create }
}

/// The fee of one public LEZ claim, from a claim check's `summary`, or "" when it says nothing
/// about a new schedule's (a token, an earlier Vest program, a refused or unread claim).
export function claimFeeSeen(s, summary) {
    var m = summary || {}
    if (isEarlier(s) || m.is_token !== false || !m.fee_simulated || m.revert_reason || !above(m.claimable || "0", "0")) return ""
    return String(m.estimated_fee || "")
}

/// What creating a LEZ schedule of `kind` and claiming from it cost: `{ create, createSeen, claim,
/// claimSeen }`. `…Seen` is true for a fee read this session; otherwise it is the measured one, on
/// the network it was measured on, or "".
export function lezScheduleFees(kind, network, seen) {
    var key = feeKey(network)
    var mine = seen && key !== "" && seen.key === key ? seen : { claim: "", create: {} }
    var measured = key !== "" && key === feeKey(MEASURED_ON)
    var create = mine.create[kind] || ""
    return {
        create: create !== "" ? create : !measured ? ""
            : kind === "milestone" ? MEASURED_NATIVE_CREATE_MILESTONE_FEE
            : kind === "cliff-linear" ? MEASURED_NATIVE_CREATE_CLIFF_FEE : MEASURED_NATIVE_CREATE_FEE,
        createSeen: create !== "",
        claim: mine.claim !== "" ? mine.claim : measured ? MEASURED_PUBLIC_CLAIM_FEE : "",
        claimSeen: mine.claim !== ""
    }
}

/// The network fee, said before Create is pressed. `fees` (`lezScheduleFees`) only for LEZ; without
/// it, or without a figure for this network, words only.
export function createFeeNote(signer, fees, decimals) {
    var f = fees || {}
    var names = signer === "names"
    if (!f.create)
        return "There is also a network fee, paid in LEZ on top of the amount."
            + (names ? " Names Wallet shows it before anything is sent." : "")
    return "Creating also costs a network fee on top of the amount: about " + lezText(f.create, decimals)
        + (f.createSeen ? " last time." : " when last measured.")
        + (names ? " Names Wallet shows the exact fee before anything is sent." : "")
}

/// The whole LEZ amount typed on the form, in base units; "" while any of it is empty or invalid.
export function typedLezAmount(kind, amountText, tranches, decimals) {
    if (kind !== "milestone") return toBase(amountText, decimals)
    var parts = (tranches || []).map(function(t) { return toBase(t, decimals) })
    return parts.length === 0 || parts.indexOf("") >= 0 ? "" : sumAmounts(parts)
}

/// The warning when a LEZ schedule of `amount` is less than one claim from it costs, or "".
export function createClaimWarning(amount, fees, decimals) {
    var a = String(amount || ""), f = fees || {}
    if (a === "" || !f.claim || !above(f.claim, a)) return ""
    return "Claiming costs them about " + lezText(f.claim, decimals) + " each time" + (f.claimSeen ? "" : " (when last measured)")
        + ", more than the " + lezText(a, decimals) + " you're giving. They would pay more than they get."
}

/// The warning when the paying account's `balance` can't cover `amount` and the network fee, or "".
export function createFundsWarning(amount, balance, fees, decimals) {
    var a = String(amount || ""), b = balance === null || balance === undefined ? "" : String(balance).trim()
    if (a === "" || !/^\d+$/.test(b)) return ""
    var holds = "The paying account holds " + lezText(b, decimals)
    if (atLeast(a, b)) return holds + ". That doesn't cover " + lezText(a, decimals) + " and the network fee."
    if (fees && fees.create && above(sumAmounts([a, fees.create]), b))
        return holds + ". That probably won't cover " + lezText(a, decimals) + " and the network fee."
    return ""
}

/// C11: the line above Create when it can't go ahead because the typed token was refused ("" when
/// it can).
export function createRefusedLine(assetMode, tokenRefusal) {
    if (assetMode !== "custom" || !tokenRefusal) return ""
    var said = clean(tokenRefusal).replace(/[.\s]+$/, "")
    // A refusal that already says what to do (the earlier token program's) isn't told twice.
    if (/or pay in LEZ$/.test(said)) return "Create is off: " + said + "."
    return "Create is off: " + said + ". Choose another token, or pay in LEZ."
}

/// The token a schedule pays, as the claim card names it: its name, else a short id.
export function scheduleTokenName(s) {
    var x = s || {}
    if (isNative(x.token)) return TOKEN
    if (x.tokenLabel) return clean(x.tokenLabel)
    var name = clean(x.token_name || "").trim()
    return name !== "" ? name : "token " + short(x.token_base58 || base58Of(x.token || ""))
}

/// The name of the token in a holding row, else "token <short id>".
function holdingTokenName(h) {
    var name = tokenInfo(h).name
    return name !== "" ? name : "token " + short(String((h && (h.definition || h.definition_hex)) || ""))
}

/// Journey round vt1, item 1: the `token_holdings` rows that matter for schedule `s`. An earlier
/// schedule's claim lands in a holding of its own deployment's token program (VESTTEST on
/// DtFUN7), so its rows are that deployment's entry in `earlier` (matched by Vest program, else
/// token program); the others' are the network's (`current`, under `currentProgram`). An earlier
/// schedule with no entry uses `current` when that is its token program (Settings naming the
/// earlier program: the module then reads that program's holdings as its own). null when they
/// aren't known: not read yet, or that deployment's read failed (then the claim check decides,
/// never "Free").
export function holdingsForSchedule(s, current, earlier, loaded, currentProgram) {
    if (!loaded) return null
    if (!isEarlier(s)) return current || []
    var list = earlier || []
    var pick = function(test) {
        for (var i = 0; i < list.length; i++) if (list[i] && test(list[i])) return list[i]
        return null
    }
    var entry = (s.program ? pick(function(e) { return String(e.program || "") === String(s.program) }) : null)
        || (s.token_program ? pick(function(e) { return String(e.token_program || "") === String(s.token_program) }) : null)
    if (!entry) {
        var same = currentProgram && s.token_program && String(currentProgram) === String(s.token_program)
        return same ? (current || []) : null
    }
    if (entry.error || !Array.isArray(entry.holdings)) return null
    return entry.holdings
}

/// Find the holding account for `s`'s token in `holdings` under the one-account-per-token rule:
/// (a) the beneficiary account itself if it holds `s`'s token,
/// (b) the fixed ATA holding for `(beneficiary, s.token)` if it exists,
/// (c) any other ordinary account in `holdings` holding `s`'s token (highest balance wins).
/// Same rule on ALL wallets (Names Wallet signer and LEZ wallet folder).
export function findTokenHoldingForSchedule(s, holdings, addedTokens, signer) {
    if (!s || isNative(s.token)) return null
    var def = String(s.token_base58 || s.token || "").trim()
    var defLower = def.toLowerCase()
    var defB58 = base58Of(def)
    var benB58 = base58Of(s.beneficiary || "")
    var benLower = String(s.beneficiary || "").trim().toLowerCase()
    var matches = (holdings || []).filter(function(h) {
        if (!h) return false
        return String(h.definition || "").trim() === defB58
            || String(h.definition_hex || "").trim().toLowerCase() === defLower
            || (s.token && String(h.definition_hex || "").trim().toLowerCase() === String(s.token).toLowerCase())
    })
    if (matches.length === 0) return null
    // (a) Beneficiary itself holding the token.
    for (var i = 0; i < matches.length; i++) {
        var h = matches[i]
        if (h.is_ata) continue
        var hB58 = String(h.account_base58 || base58Of(h.account || "")).trim()
        var hHex = String(h.account || "").trim().toLowerCase()
        if ((benB58 !== "" && hB58 === benB58) || (benLower !== "" && hHex === benLower)) return h
    }
    // (b) Fixed ATA for this beneficiary ONLY (never another owner's fixed account).
    for (var j = 0; j < matches.length; j++) {
        var a = matches[j]
        if (!a.is_ata) continue
        var oB58 = String(a.owner_base58 || base58Of(a.owner || "")).trim()
        var oHex = String(a.owner || "").trim().toLowerCase()
        if ((benB58 !== "" && oB58 === benB58) || (benLower !== "" && oHex === benLower)) return a
    }
    // (c) Any existing ordinary holding (never another owner's fixed ATA).
    var ordinary = matches.filter(function(m) { return !m.is_ata })
    if (ordinary.length) return pickPreferredHolding(ordinary, "")
    return null
}

/// Whether `pendingSend` (e.g. `walletSendJob`) is a pending fixed-account set-up (`add_token`)
/// for schedule `s`'s `(beneficiary, token)` pair. Returns the pending job or null.
export function pendingSetupForSchedule(s, pendingSend) {
    if (!s || isNative(s.token) || !pendingSend) return null
    if (!pendingSend.job && !pendingSend.pendingStart) return null
    if (pendingSend.kind !== "add_token") return null
    var tokKey = normalizeAccountKey(s.token_base58 || s.token || "")
    var jobTokKey = normalizeAccountKey(pendingSend.definition || "")
    if (tokKey === "" || jobTokKey === "" || tokKey !== jobTokKey) return null
    var benKey = normalizeAccountKey(s.beneficiary || "")
    var jobOwnerKey = normalizeAccountKey(pendingSend.owner || "")
    if (jobOwnerKey !== "") return benKey !== "" && jobOwnerKey === benKey ? pendingSend : null
    if (pendingSend.scheduleId !== undefined && pendingSend.scheduleId !== null && String(pendingSend.scheduleId) !== "")
        return String(pendingSend.scheduleId) === String(s.id) ? pendingSend : null
    return null
}

/// Receiver status for a token schedule under the one-account-per-token rule (same on ALL wallets):
/// - If the user already has an account holding this token (beneficiary itself, beneficiary's own
///   fixed ATA, or existing ordinary holding — NEVER another owner's fixed ATA) -> public claims go
///   straight to it.
/// - Else if this beneficiary's fixed account set-up is currently pending -> shows
///   "Your <token> account (<short>) is being set up · transaction <short>."
/// - Else for an earlier-deployment token in wallet-folder mode -> can be claimed privately.
/// - Else -> `needsSetup: true` and `ready: !blocked` so pressing "Check claim" opens the one
///   sheet "Set up your account for <token>" (showing token id, fixed address, fee; one approval;
///   then the claim). Never blocks on beneficiary holding another token when ATA is configured!
export function receiverTokenStatus(s, holdings, loaded, addedTokens, signer, blocked, names, ataConfigured, pendingSend, holdingsError) {
    if (!s || isNative(s.token)) return null
    var hasAta = ataConfigured !== false
    var token = scheduleTokenName(s)
    if (!loaded) {
        var errText = String(holdingsError || "").trim()
        if (errText !== "") {
            return {
                ready: !blocked,
                loading: false,
                error: true,
                destAccount: "",
                destHex: "",
                needsAddToken: false,
                needsSetup: hasAta,
                setupPending: false,
                resuming: false,
                blockedByOther: false,
                buttonLabel: "",
                line: userReadErrorText({ error: errText }, USER_READ_TIMEOUT_LINE)
            }
        }
        return {
            ready: false,
            loading: true,
            error: false,
            destAccount: "",
            destHex: "",
            needsAddToken: false,
            needsSetup: false,
            setupPending: false,
            resuming: false,
            blockedByOther: false,
            buttonLabel: "",
            line: "Checking your wallet for a " + token + " account…"
        }
    }
    var existing = findTokenHoldingForSchedule(s, holdings, addedTokens, signer)
    if (existing) {
        var acctB58 = String(existing.account_base58 || base58Of(existing.account || ""))
        return {
            ready: !blocked,
            loading: false,
            destAccount: acctB58,
            destHex: String(existing.account || ""),
            isAta: !!existing.is_ata,
            needsAddToken: false,
            needsSetup: false,
            setupPending: false,
            resuming: false,
            blockedByOther: false,
            buttonLabel: "",
            line: "Public claims go to your " + token + " account (" + short(acctB58) + ")."
        }
    }
    var pending = pendingSetupForSchedule(s, pendingSend)
    if (pending) {
        var pendingAcct = String(pending.account || "").trim()
        var pendingTx = clean(String(pending.txHash || "")).trim()
        var acctPart = pendingAcct ? " (" + short(pendingAcct) + ")" : ""
        var pendingLine = pendingTx !== ""
            ? "Your " + token + " account" + acctPart + " is being set up · transaction " + short(pendingTx) + "."
            : "Your " + token + " account" + acctPart + " is being set up…"
        return {
            ready: false,
            loading: false,
            destAccount: pendingAcct,
            destHex: "",
            isAta: true,
            needsAddToken: false,
            needsSetup: false,
            setupPending: true,
            resuming: false,
            pendingAccount: pendingAcct,
            pendingTx: pendingTx,
            blockedByOther: false,
            buttonLabel: "",
            line: pendingLine
        }
    }
    if (signer === "wallet" && isEarlier(s)) {
        return {
            ready: false,
            loading: false,
            destAccount: "",
            destHex: "",
            needsAddToken: false,
            needsSetup: false,
            resuming: false,
            pendingAccount: "",
            blockedByOther: false,
            buttonLabel: "",
            line: token + " is from an earlier Vest deployment and this wallet has no holding for it. It can be claimed privately."
        }
    }
    if (hasAta) {
        return {
            ready: !blocked,
            loading: false,
            destAccount: "",
            destHex: "",
            needsAddToken: false,
            needsSetup: true,
            resuming: false,
            pendingAccount: "",
            blockedByOther: false,
            buttonLabel: "Set up your account for " + token,
            line: "You don't have a " + token + " account yet. Press Check claim to set up your fixed " + token + " account (one approval), then claim."
        }
    }
    // Custom network without ATA program configured: fall back to beneficiary-slot check.
    var other = beneficiarySlotTaken(s, holdings)
    if (other) {
        return {
            ready: false,
            loading: false,
            destAccount: "",
            destHex: "",
            needsAddToken: false,
            needsSetup: false,
            resuming: false,
            blockedByOther: true,
            otherToken: holdingTokenName(other),
            buttonLabel: "",
            line: "Your account " + short(base58Of(s.beneficiary)) + " already holds " + holdingTokenName(other) + ", so it can't hold " + token + " too. Claim privately instead."
        }
    }
    return {
        ready: !blocked,
        loading: false,
        destAccount: base58Of(s.beneficiary),
        destHex: String(s.beneficiary || ""),
        needsAddToken: false,
        needsSetup: true,
        resuming: false,
        blockedByOther: false,
        buttonLabel: "",
        line: ""
    }
}

/// Item 4: the beneficiary's own public account holds a DIFFERENT token of the token program,
/// AND no other account in `holdings` holds `s`'s token. The holding row in the way, or null.
export function beneficiarySlotTaken(s, holdings) {
    if (!s || isNative(s.token)) return null
    if (findTokenHoldingForSchedule(s, holdings)) return null
    var mine = holdingsForAccount(holdings, s.beneficiary)
    if (!mine.length) return null
    if (findHolding(mine, s.token) || (s.token_base58 && findHolding(mine, s.token_base58))) return null
    return mine[0]
}

/// Item 4: the sentence on the claim card before any press ("" when the account can receive,
/// or whenever the network configures ATA so the fixed account never collides with another token).
export function slotTakenLine(s, holdings, ataConfigured) {
    if (ataConfigured !== false) return ""
    var h = beneficiarySlotTaken(s, holdings)
    if (!h) return ""
    var token = scheduleTokenName(s)
    return "Your account " + short(base58Of(s.beneficiary)) + " already holds " + holdingTokenName(h)
        + ", so it can't hold " + token + " too. Claim privately instead."
}

/// Format a holding row's balance clause for destination details:
/// shows the real balance when > 0 ("holds 180 Names"), and "set up, empty" at 0 (never "holds" at 0).
export function holdingBalanceClause(holding) {
    if (!holding) return "set up, empty"
    var bal = String(holding.balance || "0")
    if (!above(bal, "0")) return "set up, empty"
    var disp = holding.balance_display || tokenAmountOf(bal, holding)
    return "holds " + disp
}

/// Vest 0.10.3+: the detail of the public claim choice: for a token schedule, names the holding
/// account with its real balance (or "set up, empty" at 0), or the pending set-up, or notes the
/// fixed account will be set up on first claim. While `!loaded` on a token schedule, NEVER falls
/// back to the beneficiary/owner address: shows the known fixed account (`knownDest`), pending
/// set-up account, or `"Checking…"`.
export function ownDestinationDetail(s, holdings, loaded, blocked, names, addedTokens, signer, ataConfigured, pendingSend, knownDest) {
    if (!s) return ""
    if (blocked) return "Needs Names Wallet 0.21.0"
    var label = labelled(s.beneficiary, names)
    if (isNative(s.token)) return label
    var token = scheduleTokenName(s)
    var pending = pendingSetupForSchedule(s, pendingSend)
    if (!loaded) {
        if (pending) {
            var pAcct0 = String(pending.account || "").trim()
            var pTx0 = clean(String(pending.txHash || "")).trim()
            return (pAcct0 ? short(pAcct0) : "Fixed " + token + " account")
                + " · being set up" + (pTx0 ? " · transaction " + short(pTx0) : "")
        }
        var hint = String(knownDest || "").trim()
        if (hint !== "" && normalizeAccountKey(hint) !== normalizeAccountKey(s.beneficiary || "")) {
            return short(base58Of(hint))
        }
        return "Checking…"
    }
    var existing = findTokenHoldingForSchedule(s, holdings, addedTokens, signer)
    if (existing) {
        var acctLabel = labelled(existing.account || existing.account_base58, names)
        return acctLabel + " · " + holdingBalanceClause(existing)
    }
    if (pending) {
        var pAcct = String(pending.account || "").trim()
        var pTx = clean(String(pending.txHash || "")).trim()
        return (pAcct ? short(pAcct) : "Fixed " + token + " account")
            + " · being set up" + (pTx ? " · transaction " + short(pTx) : "")
    }
    if (ataConfigured !== false) return "Fixed " + token + " account · set up on first claim"
    var mine = holdingsForAccount(holdings, s.beneficiary)
    if (!mine.length) return label + " · needs a " + token + " holding first"
    return label + " · " + holdingBalanceClause(mine[0])
}

/// Vest 0.10.3: said before the claim card once a holding set-up has landed.
export function setupDoneLine(account, token) {
    return "Set up: " + (account || "your account") + " can now receive " + (token || "the token") + "."
}

/// "Another of my accounts" for a claim: for NATIVE LEZ schedules only.
/// Under the one-token-per-account rule, token schedules NEVER offer another public account as a
/// destination choice (they automatically claim to the receiver's account for that token).
export function claimDestinations(s, accounts, holdings, loaded, blocked, names) {
    if (!s || !isNative(s.token)) return []
    var ben = base58Of(s.beneficiary || "")
    var out = []
    ;(accounts || []).forEach(function(a) {
        if (!a || a["private"] === true || a.account_kind === "private") return
        var b58 = String(a.base58 || base58Of(a.id || "")).replace(/^Public\//, "")
        if (b58 === "" || b58 === ben) return
        var label = a.name ? clean(a.name) + " · " + short(b58) : labelled(a.id || b58, names)
        out.push({
            id: "Public/" + b58,
            base58: b58,
            label: label,
            status: "lez",
            detail: "Receives " + TOKEN,
            why: "",
            usable: true
        })
    })
    return out
}

/// Item 4: the destination to preselect when the beneficiary's own account can't receive: an
/// account that holds the token (or any, for LEZ), else one that can set its holding up, else
/// the first private account. "" when none works.
export function workingDestination(dests, privateIds) {
    var list = dests || []
    var order = ["holds", "lez", "free", "unknown"]
    for (var k = 0; k < order.length; k++)
        for (var i = 0; i < list.length; i++)
            if (list[i].usable && list[i].status === order[k]) return list[i].id
    var priv = (privateIds || []).filter(function(p) { return !!p })
    return priv.length ? String(priv[0]) : ""
}

/// Whether the claim destination `dest` ("public", "Public/<base58>" or "Private/<base58>") is
/// still one Vest was given (after the accounts are read again).
export function destinationKept(dest, accounts, privateIds) {
    var d = String(dest || "")
    if (d === "public") return true
    if (d.indexOf("Public/") === 0) {
        var b = d.substr(7)
        return (accounts || []).some(function(a) {
            return a && a["private"] !== true && String(a.base58 || base58Of(a.id || "")) === b
        })
    }
    return (privateIds || []).indexOf(d) >= 0
}

/// Item 3: the line under the destination choices.
export function destinationLine(dest, s, privateProofMinutesText, names) {
    var d = String(dest || "public")
    if (d.indexOf("Private/") === 0)
        return "A private claim goes to a one-time address that only your wallet can link to your private account. Proving runs on this computer and takes about " + privateProofMinutesText + " minutes on a recent Mac."
    if (d.indexOf("Public/") === 0)
        return "A public claim pays " + labelled(d, names) + " in the open: anyone can see the amount and where it went. You approve it in Names Wallet as " + labelled(s ? s.beneficiary : "", names) + ", the account the schedule pays."
    return "A public claim pays your account in the open: anyone can see the amount and where it went."
}

/// Item 3: the set-up offer for another of my accounts (`r`: the claim_call_to answer; `dest`:
/// its label): it is approved by that account, and the claim follows.
export function holdingSetupOfferFor(r, dest) {
    var token = setupTokenName(r)
    return {
        title: "Set up a " + token + " holding on " + dest + " first?",
        button: "Set up the " + token + " holding",
        line: dest + " has no " + token + " holding yet, so it can't receive this claim. Set it up first: in Names Wallet, approve as " + dest + ". The claim follows once that has landed."
    }
}

/// Which account approves in Names Wallet for this confirm ("" when nothing to say). Names
/// Wallet lets the person pick the signing account, so Vest says which.
export function approveAsLine(c, names) {
    if (!c || c.isPrivate || !c.approveAs) return ""
    return "In Names Wallet, approve as " + labelled(c.approveAs, names) + "."
}

/// Item 5: the privacy disclosure as paragraphs: its first line is the title; long account ids
/// are shortened (they wrapped over many lines at 390 px).
export function disclosureParts(text) {
    var lines = String(text == null ? "" : text).split(/\n+/).map(function(l) {
        return clean(l).trim().replace(/\b(Public\/|Private\/)?([1-9A-HJ-NP-Za-km-z]{32,44})\b/g, function(m, pre, id) { return (pre || "") + short(id) })
    }).filter(function(l) { return l !== "" })
    return { title: lines.length ? lines[0] : "", paragraphs: lines.slice(1) }
}

/// Item 5: "Acting for …" from what Names Wallet gave just now (`granted`: [{account,
/// account_kind}]), as rows actingForLine takes; so it never shows the accounts of the last
/// connection while the module's own list is read again.
export function grantedRows(granted) {
    return (granted || []).filter(function(a) { return a && a.account }).map(function(a) {
        var acct = String(a.account)
        var isPrivate = a.account_kind === "private" || acct.indexOf("Private/") === 0
        return isPrivate ? { account: acct, account_kind: "private", "private": true }
            : { id: acct.replace(/^Public\//, ""), base58: acct.replace(/^Public\//, ""), "private": false }
    })
}

// ── 0.11.0: read-only mode + signer picker (Names Wallet or LEZ wallet folder) ──────────────

export const WALLET_FOLDER_HINT = "~/.lee/wallet"
export const WALLET_FOLDER_WARNING = "Do not use the same wallet folder in another app at the same time."
export const WALLET_LOCKED_TEXT = "Wallet folder locked: enter the password to use it."
export const WALLET_PROVING_BASE = "Proving on this computer; this takes 5–10 minutes. Keep Vest open."
export const WALLET_PROVING_LOCK_LINE = "A private claim is still proving. Wait for it to finish before changing signers or network settings."
export const WALLET_POLL_RETRY_LINE = "Still proving; checking again…"
export const WALLET_SENDING_BASE = "Preparing and signing… (about 30 s)"
export const WALLET_SEND_LOCK_LINE = "A transaction is still being sent. Wait for it to finish before changing signers or network settings."
export const WALLET_SEND_POLL_RETRY_LINE = "Still sending; checking again…"
export const WALLET_WRITE_UNCLEAR_LINE = "No answer yet. Check the list before sending again."
export const WALLET_POLL_MAX_FAILURES = 60
export const WALLET_START_IDLE_MIN_MS = 60000

/// Re-label existing (e.g. read-only) schedule rows with `mine` flags using the newly opened
/// wallet's accounts so opening a wallet on top of a read-only list never blanks the screen while
/// waiting for `list()` to return.
export function relabelSchedulesForWallet(schedules, accounts) {
    var list = schedules || []
    var keys = {}
    var count = 0
    ;(accounts || []).forEach(function(a) {
        if (!a) return
        var k = normalizeAccountKey(a.base58 || a.id || a.account || "")
        if (k) { keys[k] = true; count += 1 }
    })
    if (count === 0) return list
    return list.map(function(s) {
        if (!s) return s
        var ben = normalizeAccountKey(s.beneficiary || "")
        var cre = normalizeAccountKey(s.creator || "")
        var can = normalizeAccountKey(s.cancel_authority || "")
        var mil = normalizeAccountKey(s.milestone_authority || "")
        var mine = {
            beneficiary: !!(ben && keys[ben]),
            creator: !!(cre && keys[cre]),
            cancel_authority: !!(can && keys[can]),
            milestone_authority: !!(mil && keys[mil])
        }
        return Object.assign({}, s, { mine: mine, mine_labeled: true })
    })
}

function keepUnlabeledReadOnly(list, hasSigner, accountsLoaded) {
    return !!hasSigner && accountsLoaded === false && list.some(function(s) {
        return s && s.read_only === true && !s.mine_labeled
    })
}

/// Schedules shown on the receiving tabs (all categories), sorted by a fixed stable key.
export function visibleRecipientSchedules(schedules, hasSigner, accountsLoaded, pending) {
    var list = schedules || []
    var filtered = (!hasSigner || keepUnlabeledReadOnly(list, hasSigner, accountsLoaded))
        ? list
        : list.filter(function(s) { return s && s.mine && s.mine.beneficiary })
    return sortSchedulesStable(filtered, pending)
}

/// Schedules shown on Paying out, sorted by a fixed stable key (claimable first, then number, then code).
export function visibleMySchedules(schedules, hasSigner, accountsLoaded, pending) {
    var list = schedules || []
    var filtered = (!hasSigner || keepUnlabeledReadOnly(list, hasSigner, accountsLoaded))
        ? list
        : list.filter(function(s) {
            return s && s.mine && (s.mine.creator || s.mine.cancel_authority || s.mine.milestone_authority)
        })
    return sortSchedulesStable(filtered, pending)
}

/// Schedules shown in `category` ("claimable" | "unvested" | "closed"), sorted by a fixed stable key.
/// With a signer: only schedules paying your accounts, except while read-only rows are still
/// waiting for the newly opened wallet's accounts (`accountsLoaded === false`) so the list never
/// blanks on wallet open.
/// Without a signer (read-only mode): all schedules read from the chain in that category.
export function visibleSchedules(schedules, category, hasSigner, accountsLoaded, pending) {
    var list = schedules || []
    var filtered = (!hasSigner || keepUnlabeledReadOnly(list, hasSigner, accountsLoaded))
        ? list.filter(function(s) { return receiveCategory(s, pending) === category })
        : paying(list, category, pending)
    return sortSchedulesStable(filtered, pending)
}

/// Menu items with badge counts. With no signer (read-only), side badges show no counts (`-1`)
/// because network schedules do not belong to the viewer.
export function visibleMenuItems(schedules, hasSigner, accountsLoaded, pending) {
    if (!hasSigner) {
        return MENU.map(function(m) {
            return { key: m.key, label: m.label, count: -1 }
        })
    }
    var counts = {
        claimable: visibleSchedules(schedules, "claimable", hasSigner, accountsLoaded, pending).length,
        unvested: visibleSchedules(schedules, "unvested", hasSigner, accountsLoaded, pending).length
    }
    return MENU.map(function(m) {
        return { key: m.key, label: m.label, count: counts[m.key] === undefined ? -1 : counts[m.key] }
    })
}

/// Find the matching schedule after a list refresh, falling back from `id` to `address_base58`
/// when read-only rows (base58 ids) are replaced by wallet rows (numeric ids).
export function findScheduleMatch(schedules, currentId, fallbackAddress) {
    var list = schedules || []
    var wantId = currentId !== undefined && currentId !== null ? String(currentId) : ""
    if (wantId !== "") {
        for (var i = 0; i < list.length; i++) {
            if (list[i] && String(list[i].id) === wantId) return list[i]
        }
    }
    var wantAddr = normalizeAccountKey(fallbackAddress || wantId)
    if (wantAddr !== "") {
        for (var j = 0; j < list.length; j++) {
            var s = list[j]
            if (!s) continue
            var addr = normalizeAccountKey(s.address_base58 || s.address || "")
            if (addr && addr === wantAddr) return s
        }
    }
    return null
}

/// Turn a wallet-folder open/configure error into one plain sentence (never echoing a password).
export function walletFolderError(error) {
    var raw = clean(String(error || "")).trim()
    if (raw === "") return "Couldn't open the wallet folder."
    var low = raw.toLowerCase()
    if (low.indexOf("no wallet at") >= 0 || low.indexOf("no lez wallet folder") >= 0 || low.indexOf("missing storage.json") >= 0)
        return "No LEZ wallet folder found at that path."
    if (low.indexOf("encrypted") >= 0 || low.indexOf("wallet folder is locked") >= 0 || low.indexOf("give its password") >= 0)
        return "This wallet folder is locked. Enter its password to open it."
    if (low.indexOf("wrong password") >= 0 || low.indexOf("decrypt") >= 0 || low.indexOf("aead") >= 0 || low.indexOf("cipher") >= 0 || low.indexOf("failed to load storage") >= 0)
        return "Wrong password for this wallet folder."
    if (low.indexOf("serves zone") >= 0 || low.indexOf("serves chain") >= 0 || low.indexOf("wrong zone") >= 0 || low.indexOf("expected chain or zone") >= 0)
        return "This network does not match the expected chain or zone. Check Network settings."
    return raw
}

/// Top signer banner state when no signer is active (returns null when a signer is active or
/// when the multi-wallet picker is on screen).
export function signerBanner(opts) {
    var o = opts || {}
    if (o.hasSigner) return null
    if (o.namesState === "choose") return null
    var namesMissing = ["missing", "none", "unsupported"].indexOf(o.namesState) >= 0
    if (o.walletFolderLocked) {
        var dir = clean(o.walletDir || "").trim()
        return {
            mode: "locked",
            title: "Wallet folder locked",
            body: WALLET_LOCKED_TEXT + (dir !== "" ? " Folder: " + dir + "." : ""),
            namesMissing: namesMissing
        }
    }
    if (o.namesState === "otherZone") {
        var net = clean(o.networkName || "").trim()
        return {
            mode: "otherZone",
            title: net !== "" ? "Names Wallet is on another network" : "Names Wallet is on another network",
            body: "Switch Names Wallet to " + (net !== "" ? net : "Vest's network") + ", or use a LEZ wallet folder. Schedules below are read-only.",
            namesMissing: false
        }
    }
    if (namesMissing) {
        return {
            mode: "readonly",
            title: "Read-only view",
            body: "Schedules are read from the chain. Connect Names Wallet or use a LEZ wallet folder to sign.",
            namesMissing: true
        }
    }
    return {
        mode: "disconnected",
        title: "Read-only view",
        body: "Connect Names Wallet or use a LEZ wallet folder to claim or create schedules.",
        namesMissing: false
    }
}

/// Plain sentence shown on an action that requires a signer when in read-only mode.
export function needsSignerLine(action) {
    if (action === "claim") return "A signer is needed to claim this schedule. Connect Names Wallet or use a LEZ wallet folder."
    if (action === "transfer") return "A signer is needed to move this schedule. Connect Names Wallet or use a LEZ wallet folder."
    if (action === "create") return "A signer is needed to create a schedule. Connect Names Wallet or use a LEZ wallet folder."
    if (action === "manage") return "A signer is needed to cancel, make permanent, or unlock a milestone. Connect Names Wallet or use a LEZ wallet folder."
    return "A signer is needed for this action. Connect Names Wallet or use a LEZ wallet folder."
}

/// Format `pre_claim_summary` for a wallet-folder public claim confirmation sheet.
/// LEZ execution and storage base fees can move between quote time and block inclusion, so a
/// simulated fee states the fee at current head plus the upper reserve bound in plain words.
/// `alarm: true` when the fee is more than the LEZ claimed (`left`: see `stillInSchedule`).
export function walletPublicFee(summary, decimals, left) {
    if (!summary) return { fee: "Working out the fee…", status: "", ok: false, action: "" }
    var est = summary.estimated_fee_display || (summary.estimated_fee ? lezText(summary.estimated_fee, decimals) : "0 LEZ")
    var resDisp = summary.fee_reserve_display || (summary.fee_reserve ? lezText(summary.fee_reserve, decimals) : "")
    var feeText = summary.fee_simulated
        ? (resDisp !== "" && resDisp !== est
            ? (est + " now (at most " + resDisp + " if the network fee rises before it is included)")
            : (est + " now (may change if the network fee moves before it is included)"))
        : (above(summary.claimable || "0", "0") ? est : "None (nothing claimable)")
    if (summary.revert_reason) {
        var rev = "The network would refuse this claim: " + clean(summary.revert_reason) + ". Nothing was sent."
        return { fee: feeText, status: rev, ok: false, action: rev }
    }
    if (!above(summary.claimable || "0", "0")) {
        return { fee: feeText, status: "Nothing is claimable right now.", ok: false, action: "" }
    }
    var over = summary.fee_simulated ? feeOverClaimLine(summary.estimated_fee, summary.claimable, summary.is_token, left, decimals) : ""
    if (summary.fee_simulated && summary.fee_covered === false) {
        var shortDisp = summary.short_by_display || (summary.short_by && above(summary.short_by, "0") ? lezText(summary.short_by, decimals) : "")
        var haveDisp = summary.fee_available_display || (summary.fee_available ? lezText(summary.fee_available, decimals) : "")
        var needDisp = summary.fee_needed_display || summary.fee_reserve_display || est
        var msg = shortDisp !== ""
            ? "Not enough LEZ for the fee: add at least " + shortDisp + (haveDisp !== "" ? " (holds " + haveDisp + "; needs " + needDisp + ")" : "") + ", then Check claim again."
            : "Not enough LEZ in the paying account to cover the fee. Nothing was sent."
        return { fee: feeText, status: over !== "" ? msg + " " + over : msg, ok: false, action: msg }
    }
    if (over !== "") return { fee: feeText, status: over + STILL_CLAIM, ok: true, action: "", alarm: true }
    var okLine = summary.fee_simulated ? "Fee check: ok" + (summary.fee_available_display ? " (holds " + summary.fee_available_display + ")" : "") : ""
    return { fee: feeText, status: okLine, ok: true, action: "" }
}

/// Format `" · fee <amount>"` for a landed result line when the module read the fee actually
/// charged on chain (`tx.fee_charged_display` / `tx.fee_charged`), or `""` when not readable.
export function txFeeSuffix(res, decimals) {
    var r = res || {}
    var tx = r.tx && typeof r.tx === "object" ? r.tx : {}
    var disp = clean(String(tx.fee_charged_display || r.fee_charged_display || "")).trim()
    if (disp !== "") return " · fee " + disp
    var raw = clean(String(tx.fee_charged || r.fee_charged || "")).trim()
    if (/^\d+$/.test(raw) && above(raw, "0")) return " · fee " + lezText(raw, decimals)
    return ""
}

/// Convert `pre_claim_summary` for a wallet-folder private claim into `{ check, parsed, disclosure }`,
/// reusing `privateFeeText` so the gas check and exact shortfall match Names Wallet's wording.
export function walletPrivateCheck(summary, decimals, names, left) {
    if (!summary) {
        return {
            check: null,
            parsed: { fee: "Working out the fee…", status: "", ok: false, action: "" },
            disclosure: ""
        }
    }
    var feeAbout = String(summary.estimated_fee || "0")
    var reserve = String(summary.fee_reserve || feeAbout)
    var needed = String(summary.fee_needed || reserve)
    var avail = summary.fee_available !== null && summary.fee_available !== undefined ? String(summary.fee_available) : null
    var shortBy = summary.short_by !== null && summary.short_by !== undefined ? String(summary.short_by) : "0"
    var reverts = !!summary.revert_reason
    var hasClaimable = above(summary.claimable || "0", "0")
    var feeOk = !summary.fee_simulated || summary.fee_covered === true
    var covered = !reverts && hasClaimable && feeOk
    var payerLabel = summary.beneficiary ? labelled(summary.beneficiary, names) : (summary.beneficiary_base58 ? short(summary.beneficiary_base58) : "the paying account")
    var action = ""
    if (reverts) {
        action = "The network would refuse this claim: " + clean(summary.revert_reason) + ". Nothing was sent."
    } else if (!hasClaimable) {
        action = "Nothing is claimable right now."
    } else if (!feeOk) {
        var shortDisp = summary.short_by_display || (above(shortBy, "0") ? lezText(shortBy, decimals) : "")
        var haveDisp = summary.fee_available_display || (avail !== null ? lezText(avail, decimals) : "")
        var needDisp = summary.fee_needed_display || summary.fee_reserve_display || lezText(needed, decimals)
        if (shortDisp !== "" && haveDisp !== "")
            action = "Add at least " + shortDisp + " to " + payerLabel + " (it holds " + haveDisp + "; the fee reserves " + needDisp + "), then Check claim again."
        else if (shortDisp !== "")
            action = "Add at least " + shortDisp + " to " + payerLabel + ", then Check claim again."
        else
            action = "Add LEZ to " + payerLabel + ", then Check claim again."
    }
    var check = {
        fee_about: feeAbout,
        fee_about_display: summary.estimated_fee_display || lezText(feeAbout, decimals),
        fee_at_most: reserve,
        fee_at_most_display: summary.fee_reserve_display || lezText(reserve, decimals),
        reserve: reserve,
        reserve_display: summary.fee_reserve_display || lezText(reserve, decimals),
        needed: needed,
        needed_display: summary.fee_needed_display || lezText(needed, decimals),
        available: avail,
        available_display: summary.fee_available_display || (avail !== null ? lezText(avail, decimals) : null),
        short_by: shortBy,
        short_by_display: summary.short_by_display || (above(shortBy, "0") ? lezText(shortBy, decimals) : ""),
        covered: covered,
        reverts: reverts,
        revert_reason: summary.revert_reason || "",
        refused: false,
        refusal: !feeOk ? "fee_short" : null,
        payer: summary.beneficiary_base58 ? "Public/" + summary.beneficiary_base58 : "",
        action: action,
        disclosure: summary.disclosure || ""
    }
    return {
        check: check,
        parsed: privateFeeText(check, decimals, {
            amount: summary.claimable, isToken: summary.fee_simulated ? summary.is_token : undefined, left: left
        }),
        disclosure: String(summary.disclosure || "")
    }
}

/// Format elapsed duration between `startedAt` and `nowMs`: "42 s" or "1 min 20 s".
export function formatElapsed(startedAt, nowMs) {
    var start = num(startedAt)
    var now = num(nowMs)
    var secs = start > 0 && now > start ? Math.floor((now - start) / 1000) : 0
    var mins = Math.floor(secs / 60)
    var rem = secs % 60
    return mins > 0 ? mins + " min " + rem + " s" : secs + " s"
}

/// Live proving progress line for wallet-folder private claims: fixed notice plus elapsed time,
/// with an optional status note (e.g. "Still proving; checking again…" after a timed-out poll).
export function walletProvingLine(startedAt, nowMs, note) {
    var base = WALLET_PROVING_BASE + " Elapsed: " + formatElapsed(startedAt, nowMs) + "."
    var extra = note ? clean(String(note)).trim() : ""
    return extra !== "" ? base + " " + extra : base
}

/// Live sending progress line for background wallet-folder sends:
/// - Once included in a block (`includedBlock > 0`) before finality (< 6 blocks deep): shows
///   `"Included in block <N> (not final yet · <c> of 6 blocks) · transaction <short>. Vest keeps checking."`
/// - Once submitted (`txHash` non-empty, or returned to waiting after an un-done block): shows
///   `"Sent · transaction <short> · waiting for the network to include it (10+ minutes on this
///   network). You can close this; Vest keeps checking."`
/// - Before submission: per-step label (when given) or "Preparing and signing… (about 30 s)",
///   plus elapsed time and optional poll retry note.
export function walletSendingLine(startedAt, nowMs, note, stepLabel, txHash, includedBlock, confirmations, finalityDepth, scanTip) {
    var hash = clean(String(txHash || "")).trim()
    var extra = note ? clean(String(note)).trim() : ""
    var blk = Number(includedBlock) || 0
    if (hash !== "" && blk > 0) {
        var depth = Number(finalityDepth) > 0 ? Number(finalityDepth) : TX_FINALITY_DEPTH
        var conf = effectiveConfirmations(blk, confirmations, depth, scanTip)
        var incBase = "Included in block " + grouped(blk)
            + " (not final yet · " + conf + " of " + depth + " blocks)"
            + " · transaction " + short(hash)
            + ". Vest keeps checking."
            + " Elapsed: " + formatElapsed(startedAt, nowMs) + "."
        return extra !== "" ? incBase + " " + extra : incBase
    }
    if (hash !== "") {
        var sentBase = "Sent · transaction " + short(hash)
            + " · waiting for the network to include it (" + NETWORK_WAIT_TIME + "). You can close this; Vest keeps checking."
            + " Elapsed: " + formatElapsed(startedAt, nowMs) + "."
        return extra !== "" ? sentBase + " " + extra : sentBase
    }
    var head = stepLabel ? clean(String(stepLabel)).trim() : ""
    var lead = head !== "" ? head : WALLET_SENDING_BASE
    var sep = /[.!?…]$/.test(lead) ? " " : ". "
    var base = lead + sep + "Elapsed: " + formatElapsed(startedAt, nowMs) + "."
    return extra !== "" ? base + " " + extra : base
}

/// Heading for the background wallet-folder send card (shown when away from the action or resumed).
export function walletSendHeading(kind) {
    if (kind === "create") return "Creating schedule"
    if (kind === "claim") return "Claiming schedule"
    if (kind === "cancel") return "Cancelling schedule"
    if (kind === "make_irrevocable") return "Making schedule permanent"
    if (kind === "signal_milestone") return "Unlocking milestone"
    if (kind === "transfer") return "Transferring schedule"
    if (kind === "add_token") return "Adding token"
    return "Sending transaction"
}

/// Controls disabled while a wallet-folder private claim is proving or a send is in progress.
export function walletProvingLock(job, sendJob, startingSend) {
    var proving = !!(job && job.job)
    var sending = !!(sendJob && (sendJob.job || sendJob.pendingStart)) || !!startingSend
    var locked = proving || sending
    return {
        proving: locked,
        sending: sending,
        canChangeSigner: !locked,
        canCloseFolder: !locked,
        canOpenFolder: !locked,
        canSaveNetwork: !locked,
        reason: proving ? WALLET_PROVING_LOCK_LINE : (sending ? WALLET_SEND_LOCK_LINE : "")
    }
}

/// Interpret the `configure` answer for opening a LEZ wallet folder:
/// keeps the read-only view and locked password field when the module fell back cleanly.
export function walletOpenOutcome(r) {
    var x = r || {}
    if (x.proving === true || x.sending === true) {
        return {
            ok: false,
            proving: x.proving === true,
            sending: x.sending === true,
            keepReadOnly: false,
            locked: false,
            error: clean(x.error || (x.sending === true ? WALLET_SEND_LOCK_LINE : WALLET_PROVING_LOCK_LINE))
        }
    }
    if (x.ok === true) {
        return { ok: true, proving: false, sending: false, keepReadOnly: false, locked: false, error: "" }
    }
    var keepReadOnly = x.connected === true
    var locked = x.signer === "wallet" && x.wallet_open !== true && x.wallet_locked === true
    return {
        ok: false,
        proving: false,
        sending: false,
        keepReadOnly: keepReadOnly,
        locked: locked,
        error: walletFolderError(x.error)
    }
}

/// Classify one `claim_private_status` poll answer: transient poll errors or timeouts keep
/// polling up to `WALLET_POLL_MAX_FAILURES` (60) consecutive failures; a missing module or
/// hitting the failure cap stops and asks the user to check the list.
export function walletClaimPollAction(r, failures) {
    var x = r || {}
    var fails = num(failures)
    if (x.ok === true) {
        if (x.status === "done") return { action: "done" }
        if (x.status === "failed") return { action: "failed", error: clean(x.error || "The private claim failed.") }
        if (x.status === "running") return {
            action: "running",
            txHash: clean(x.tx_hash || "").trim(),
            includedBlock: x.included_block !== undefined && x.included_block !== null ? Number(x.included_block) : 0,
            confirmations: x.confirmations !== undefined && x.confirmations !== null ? Number(x.confirmations) : 0,
            finalityDepth: Number(x.finality_depth) > 0 ? Number(x.finality_depth) : TX_FINALITY_DEPTH,
            reorgedFrom: x.reorged_from !== undefined && x.reorged_from !== null ? Number(x.reorged_from) : 0,
            refreshNeeded: x.refresh_needed === true
        }
        if (fails + 1 >= WALLET_POLL_MAX_FAILURES) return { action: "giveup", error: WALLET_WRITE_UNCLEAR_LINE }
        return { action: "retry", note: WALLET_POLL_RETRY_LINE }
    }
    if (x.missing === true) {
        return { action: "giveup", error: WALLET_WRITE_UNCLEAR_LINE }
    }
    if (x.unknown === true) {
        return { action: "unknown", error: clean(x.error || "Unknown private claim job.") }
    }
    if (fails + 1 >= WALLET_POLL_MAX_FAILURES) {
        return { action: "giveup", error: WALLET_WRITE_UNCLEAR_LINE }
    }
    return { action: "retry", note: WALLET_POLL_RETRY_LINE }
}

/// Classify one `wallet_send_status` poll answer:
/// - While `hasSubmittedTx` is true (transaction already submitted to the network), NEVER give up
///   with "No answer yet": keep retrying indefinitely until the transaction lands (applied or
///   reverted) or the module itself is missing.
/// - Only a send that was never submitted (`!hasSubmittedTx`) may give up after
///   `WALLET_POLL_MAX_FAILURES` consecutive failures.
export function walletSendPollAction(r, failures, hasSubmittedTx) {
    var x = r || {}
    var fails = num(failures)
    var submitted = !!hasSubmittedTx || !!(x.tx_hash && String(x.tx_hash).trim() !== "")
    if (x.ok === true) {
        var st = x.state || x.status || ""
        if (st === "done") return { action: "done", result: x.result || x, txHash: clean(x.tx_hash || "").trim() }
        if (st === "failed") {
            var res = x.result && typeof x.result === "object"
                ? x.result
                : { ok: false, error: x.error || "The transaction failed." }
            var rawErr = String(res.error || x.error || "The transaction failed.")
            var parsedPending = parseAlreadyPendingError(rawErr, res.pending_account || x.signer || "")
            var alreadyPending = !!(x.already_pending || res.already_pending || parsedPending)
            var cleanErr = parsedPending ? parsedPending.message : clean(rawErr)
            var outRes = Object.assign({}, res, { error: cleanErr })
            if (alreadyPending) {
                outRes.already_pending = true
                if (parsedPending && parsedPending.account && !outRes.pending_account) outRes.pending_account = parsedPending.account
            }
            return { action: "failed", result: outRes, error: cleanErr, alreadyPending: alreadyPending }
        }
        if (st === "running") return {
            action: "running",
            step: num(x.step),
            steps: num(x.steps),
            stepLabel: clean(x.step_label || "").trim(),
            txHash: clean(x.tx_hash || "").trim(),
            signer: clean(x.signer || "").trim(),
            nonce: x.nonce !== undefined && x.nonce !== null ? Number(x.nonce) : null,
            submittedAt: num(x.submitted_at),
            includedBlock: x.included_block !== undefined && x.included_block !== null ? Number(x.included_block) : 0,
            confirmations: x.confirmations !== undefined && x.confirmations !== null ? Number(x.confirmations) : 0,
            finalityDepth: Number(x.finality_depth) > 0 ? Number(x.finality_depth) : TX_FINALITY_DEPTH,
            reorgedFrom: x.reorged_from !== undefined && x.reorged_from !== null ? Number(x.reorged_from) : 0,
            refreshNeeded: x.refresh_needed === true,
            definition: clean(x.definition || "").trim(),
            owner: clean(x.owner || "").trim(),
            account: clean(x.account || "").trim(),
            tokenLabel: clean(x.token_label || "").trim()
        }
        if (!submitted && fails + 1 >= WALLET_POLL_MAX_FAILURES) return { action: "giveup", error: WALLET_WRITE_UNCLEAR_LINE }
        return { action: "retry", note: WALLET_SEND_POLL_RETRY_LINE }
    }
    if (x.missing === true) {
        return { action: "giveup", error: WALLET_WRITE_UNCLEAR_LINE }
    }
    if (x.unknown === true) {
        return { action: "unknown", error: WALLET_WRITE_UNCLEAR_LINE }
    }
    if (!submitted && fails + 1 >= WALLET_POLL_MAX_FAILURES) {
        return { action: "giveup", error: WALLET_WRITE_UNCLEAR_LINE }
    }
    return { action: "retry", note: WALLET_SEND_POLL_RETRY_LINE }
}

/// Classify one `wallet_send_status("")` recovery poll after a timed-out/unclear
/// `wallet_send_start`. Keeps polling until it gets a running job (switches to by-id polling),
/// a final `done`/`failed` result, a missing module / `WALLET_POLL_MAX_FAILURES` consecutive
/// failed polls (only when never submitted), or two consecutive clean `idle` answers at least
/// 60 s after the start was sent.
export function walletSendStartPollAction(r, state, nowMs) {
    var x = r || {}
    var s = state || {}
    var startSentAt = num(s.startSentAt)
    var idleHits = num(s.idleHits)
    var fails = num(s.failures)
    var hasSubmitted = !!(s.txHash && String(s.txHash).trim() !== "")
    var now = num(nowMs)
    if (x.ok === true) {
        var st = x.state || x.status || ""
        if (st === "running" && x.job) {
            return {
                action: "running",
                job: String(x.job),
                kind: String(x.kind || ""),
                elapsedMs: num(x.elapsed_ms),
                step: num(x.step),
                steps: num(x.steps),
                stepLabel: clean(x.step_label || "").trim(),
                txHash: clean(x.tx_hash || "").trim(),
                signer: clean(x.signer || "").trim(),
                nonce: x.nonce !== undefined && x.nonce !== null ? Number(x.nonce) : null,
                submittedAt: num(x.submitted_at),
                includedBlock: x.included_block !== undefined && x.included_block !== null ? Number(x.included_block) : 0,
                confirmations: x.confirmations !== undefined && x.confirmations !== null ? Number(x.confirmations) : 0,
                finalityDepth: Number(x.finality_depth) > 0 ? Number(x.finality_depth) : TX_FINALITY_DEPTH,
                reorgedFrom: x.reorged_from !== undefined && x.reorged_from !== null ? Number(x.reorged_from) : 0,
                refreshNeeded: x.refresh_needed === true,
                definition: clean(x.definition || "").trim(),
                owner: clean(x.owner || "").trim(),
                account: clean(x.account || "").trim(),
                tokenLabel: clean(x.token_label || "").trim(),
                idleHits: 0,
                failures: 0
            }
        }
        if (st === "done") return { action: "done", result: x.result || x, txHash: clean(x.tx_hash || "").trim(), idleHits: 0, failures: 0 }
        if (st === "failed") {
            var res = x.result && typeof x.result === "object"
                ? x.result
                : { ok: false, error: x.error || "The transaction failed." }
            var rawErr = String(res.error || x.error || "The transaction failed.")
            var parsedPending = parseAlreadyPendingError(rawErr, res.pending_account || x.signer || "")
            var alreadyPending = !!(x.already_pending || res.already_pending || parsedPending)
            var cleanErr = parsedPending ? parsedPending.message : clean(rawErr)
            var outRes = Object.assign({}, res, { error: cleanErr })
            if (alreadyPending) outRes.already_pending = true
            return { action: "failed", result: outRes, error: cleanErr, alreadyPending: alreadyPending, idleHits: 0, failures: 0 }
        }
        if (st === "idle") {
            var pastWindow = startSentAt > 0 && (now - startSentAt) >= WALLET_START_IDLE_MIN_MS
            var nextIdle = pastWindow ? idleHits + 1 : 0
            if (!hasSubmitted && nextIdle >= 2) {
                return { action: "giveup", error: WALLET_WRITE_UNCLEAR_LINE, idleHits: nextIdle, failures: 0 }
            }
            return { action: "retry", note: WALLET_SEND_POLL_RETRY_LINE, idleHits: nextIdle, failures: 0 }
        }
        if (!hasSubmitted && fails + 1 >= WALLET_POLL_MAX_FAILURES) {
            return { action: "giveup", error: WALLET_WRITE_UNCLEAR_LINE, idleHits: 0, failures: fails + 1 }
        }
        return { action: "retry", note: WALLET_SEND_POLL_RETRY_LINE, idleHits: 0, failures: fails + 1 }
    }
    if (x.missing === true || (!hasSubmitted && fails + 1 >= WALLET_POLL_MAX_FAILURES)) {
        return { action: "giveup", error: WALLET_WRITE_UNCLEAR_LINE, idleHits: 0, failures: fails + 1 }
    }
    return { action: "retry", note: WALLET_SEND_POLL_RETRY_LINE, idleHits: 0, failures: fails + 1 }
}

/// Whether a direct wallet-folder write reply or failed job result timed out or was unclear
/// (may still have been sent): tell the user to check the list rather than a plain red failure.
export function walletWriteUnclear(r) {
    if (!r || typeof r !== "object") return true
    if (r.ok === true) return false
    if (r.unclear === true) return true
    var err = String(r.error || "")
    if (err.trim() === "") return true
    if (/timed?\s*out|timeout|no answer from the vesting module|unreadable reply|not included|stopped unexpectedly/i.test(err)) return true
    return false
}

/// True when two milestone tranche lists hold the exact same strings.
export function sameTranches(a, b) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false
    for (var i = 0; i < a.length; i++) if (String(a[i]) !== String(b[i])) return false
    return true
}

/// Confirmation sheet copy for wallet-folder direct writes (create, cancel, irrevocable, signal, transfer).
export function walletActionSheet(kind, opts, names) {
    var o = opts || {}
    var s = o.schedule || {}
    if (kind === "create") {
        var kindLabel = o.kind === "cliff-linear" ? "cliff-linear" : (o.kind === "milestone" ? "milestone" : "linear")
        var what = "Create a " + kindLabel + " schedule of " + (o.amountDisplay || "") + " to " + (o.toLabel || "") + "."
        if (o.sponsorLine) what += " " + o.sponsorLine
        return {
            title: "Create this schedule?",
            what: what,
            from: labelled(o.creator || "", names),
            feeLine: o.feeLine || "",
            feeOk: o.feeOk !== false,
            button: "Confirm and create",
            busyLabel: "Creating…",
            grave: false
        }
    }
    var schedTitleRef = scheduleRef(s)
    var schedTitleWord = schedTitleRef !== "" ? ("schedule " + schedTitleRef) : "this schedule"
    if (kind === "cancel") {
        return {
            title: "Cancel " + schedTitleWord + "?",
            what: confirmText("cancel", s, names),
            from: labelled(s.cancel_authority || "", names),
            button: "Confirm cancel",
            busyLabel: "Cancelling…",
            grave: true
        }
    }
    if (kind === "irrevocable") {
        return {
            title: "Make " + schedTitleWord + " permanent?",
            what: confirmText("irrevocable", s, names),
            from: labelled(o.caller || s.cancel_authority || s.creator || "", names),
            button: "Confirm permanent",
            busyLabel: "Updating…",
            grave: true
        }
    }
    if (kind === "signal") {
        var idx = Number(o.index || 0)
        var amt = o.amountDisplay || ""
        return {
            title: "Unlock milestone " + (idx + 1) + " of " + schedTitleWord + "?",
            what: "Milestone " + (idx + 1) + (amt !== "" ? " (" + amt + ")" : "") + " becomes claimable by " + labelled(s.beneficiary || "", names) + ".",
            from: labelled(s.milestone_authority || "", names),
            button: "Confirm unlock",
            busyLabel: "Unlocking…",
            grave: false
        }
    }
    if (kind === "transfer") {
        return {
            title: "Move " + schedTitleWord + " to another payee?",
            what: "Move " + schedTitleWord + " to " + (o.targetLabel || o.target || "") + ". This cannot be undone.",
            from: labelled(s.beneficiary || "", names),
            button: "Confirm transfer",
            busyLabel: "Transferring…",
            grave: true
        }
    }
    return { title: "Confirm action?", what: "", from: "", button: "Confirm", busyLabel: "Sending…", grave: false }
}

// ── Job H: UX, refresh, wallet status, and scan scheduling helpers ───────────────────

/// After a claim refreshes `schedules`, stay on the page the user is on (never auto-jump from
/// Claimable to Finished/Unvested). The result line offers a `"See it under Finished"` link
/// whenever the claimed schedule moved to Finished.
export function postClaimTab(schedules, scheduleId, currentTab, hasSigner) {
    return currentTab
}

/// Whether the result line should offer a `"See it under Finished"` link: shown after a claim
/// succeeded and moved `resultFor` into Finished (`closed`) while the user stayed on another tab
/// (e.g. Claimable).
export function showSeeInFinishedLink(resultAt, resultFor, resultBad, resultSent, tab, schedules, hasSigner, accountsLoaded, pending) {
    if (String(resultAt || "") !== "claim" || resultBad || !resultSent) return false
    var sid = String(resultFor == null ? "" : resultFor).trim()
    if (sid === "" || String(tab || "") === "unvested") return false
    return visibleSchedules(schedules || [], "closed", !!hasSigner, accountsLoaded, pending).some(function(s) {
        return s && String(s.id) === sid
    })
}

/// Target `contentY` to scroll an item (`top..bottom`) into view inside a Flickable viewport
/// (`contentY`, `viewHeight`, `contentHeight`), or `null` if it is already fully visible.
export function scrollTargetY(top, bottom, contentY, viewHeight, contentHeight) {
    var t = Number(top) || 0
    var b = Number(bottom) || 0
    var y = Number(contentY) || 0
    var vh = Number(viewHeight) || 0
    var ch = Number(contentHeight) || 0
    if (vh <= 0) return null
    var maxY = Math.max(0, ch - vh)
    if (t >= y && b <= y + vh) return null
    if (t < y) return Math.max(0, Math.min(t - 24, maxY))
    return Math.max(0, Math.min(Math.min(t - 24, b - vh + 24), maxY))
}

/// Whether the bottom fallback `vest.pageResult` should be shown.
/// Never prints a claim/transfer/manage/create result at the bottom of Settings (Settings shows
/// only its own `settingsResult` or a global `resultAt === ""` line).
export function pageResultActive(state) {
    var s = state || {}
    var at = String(s.resultAt || "")
    var tab = String(s.tab || "")
    var rFor = String(s.resultFor || "")
    var selId = String(s.selectedId || "")
    if (at === "") return true
    if (tab === "settings") return false
    if (at === "settings") return true
    if (at === "claim") return !(s.receiving && selId !== "" && (rFor === "" || selId === rFor))
    if (at === "transfer") return !(s.receiving && s.canWrite && selId !== "" && s.selectedTransferable && !s.selectedClosed && (rFor === "" || selId === rFor))
    if (at === "manage") {
        var ids = s.myScheduleIds || []
        return !(tab === "pay" && ids.some(function(id) { return String(id) === rFor }))
    }
    if (at === "create") return !(tab === "pay" && s.connected)
    return false
}

/// Small plain line shown only when a background `list` refresh timed out while the schedule list
/// is empty or stale.
export const LIST_STILL_LOADING_LINE = "Still loading your schedules…"

/// Whether a failed `list` reply is a timeout / transient no-answer error.
export function isListTimeoutError(reply) {
    if (!reply || reply.ok) return false
    if (reply.unclear === true || reply.timeout === true) return true
    return /timeout|timed out|no answer|did not answer/i.test(String(reply.error || ""))
}

/// Whether a failed user-read reply is a timeout / no-answer error.
export function isUserReadTimeoutError(reply) {
    if (!reply || reply.ok) return false
    if (reply.timeout === true || reply.unclear === true) return true
    return /timeout|timed out|no answer|did not answer/i.test(String(reply.error || ""))
}

/// Plain error line for a user read: timeout / no-answer errors always become
/// `"The network did not answer. Try again."`.
export function userReadErrorText(reply, fallback) {
    if (isUserReadTimeoutError(reply)) return USER_READ_TIMEOUT_LINE
    var msg = reply && reply.error ? clean(String(reply.error)).trim() : ""
    return msg !== "" ? msg : (fallback || USER_READ_TIMEOUT_LINE)
}

/// Return the ids of pending user reads whose elapsed time at `nowMs` has reached `timeoutMs`
/// (defaults to `USER_READ_TIMEOUT_MS` = 60 s).
export function expiredUserReadIds(pending, nowMs, timeoutMs) {
    var now = Number(nowMs) || 0
    var limit = Number(timeoutMs) > 0 ? Number(timeoutMs) : USER_READ_TIMEOUT_MS
    var out = []
    if (!pending) return out
    if (Array.isArray(pending)) {
        for (var i = 0; i < pending.length; i++) {
            var e = pending[i]
            if (!e) continue
            var cap = Number(e.timeout) > 0 ? Math.min(Number(e.timeout), limit) : limit
            if (now - (Number(e.startedAt) || 0) >= cap) out.push(String(e.id))
        }
        return out
    }
    var keys = Object.keys(pending)
    for (var k = 0; k < keys.length; k++) {
        var key = keys[k]
        var entry = pending[key]
        if (!entry) continue
        var entryCap = Number(entry.timeout) > 0 ? Math.min(Number(entry.timeout), limit) : limit
        if (now - (Number(entry.startedAt) || 0) >= entryCap) out.push(key)
    }
    return out
}

/// Decide how the UI reacts to a `list` reply:
/// - Background refresh timeout (or timeout while scan runs): never show a red error; retry
///   quietly, and show the small plain `"Still loading your schedules…"` only if the list is
///   empty or stale.
export function listRefreshOutcome(reply, state) {
    var r = reply || {}
    var s = state || {}
    if (r.ok) {
        return { ok: true, showRedError: false, retry: false, retryDelayMs: 0, quietLine: "", error: "" }
    }
    if (isListTimeoutError(r) && (s.background || s.scanRunning)) {
        var retries = (Number(s.retries) || 0) + 1
        var needsQuiet = !s.hasSchedules || !!s.listStale
        return {
            ok: false,
            showRedError: false,
            retry: true,
            retryDelayMs: scanRetryDelay(retries),
            quietLine: needsQuiet ? LIST_STILL_LOADING_LINE : "",
            error: ""
        }
    }
    return {
        ok: false,
        showRedError: true,
        retry: false,
        retryDelayMs: 0,
        quietLine: "",
        error: r.error || "Couldn't read your schedules."
    }
}

/// Immediate `walletSendJob` record created as soon as a wallet-folder send starts (before
/// `wallet_send_start` answers) so the `"Sending… waiting for the network to include it"` line
/// shows at once instead of leaving only `"Claiming…"` on the button.
export function initialWalletSendJob(token, kind, meta, nowMs) {
    var m = meta || {}
    var started = Number(nowMs) || Date.now()
    return {
        token: token,
        job: "",
        pendingStart: true,
        kind: String(kind || ""),
        workingOn: m.workingOn || String(kind || ""),
        resultAt: m.resultAt || "",
        resultFor: m.resultFor || "",
        scheduleId: m.scheduleId || "",
        startedAt: started,
        startSentAt: started,
        stepLabel: m.stepLabel || "",
        txHash: m.txHash || "",
        signer: m.signer || "",
        nonce: m.nonce !== undefined ? m.nonce : null,
        submittedAt: m.submittedAt || 0,
        includedBlock: Number(m.includedBlock) || 0,
        confirmations: Number(m.confirmations) || 0,
        finalityDepth: Number(m.finalityDepth) > 0 ? Number(m.finalityDepth) : TX_FINALITY_DEPTH,
        reorgedFrom: Number(m.reorgedFrom) || 0,
        definition: m.definition || "",
        owner: m.owner || "",
        account: m.account || "",
        tokenLabel: m.tokenLabel || "",
        pollNote: "",
        pollFailures: 0,
        idleHits: 0,
        sentValues: m.sentValues || null,
        onDone: m.onDone || null,
        onFailed: m.onFailed || null,
        fallbackError: m.fallbackError || "Couldn't send this transaction."
    }
}

/// Status line for an open LEZ wallet folder: shows `"Opening…"` until the accounts are read
/// so `"Open (0 accounts)"` never flashes before the real count arrives.
export function walletFolderStatusLine(walletOpen, accountsLoaded, accountCount) {
    if (!walletOpen) return ""
    if (!accountsLoaded) return "Opening…"
    var n = Math.max(0, Number(accountCount) || 0)
    return "Open (" + n + (n === 1 ? " account)" : " accounts)")
}

/// Whether a `token_holdings` answer is still the newest request for the current connection.
export function holdingsRefreshCurrent(reqGen, curGen, reqConnGen, curConnGen, hasSigner) {
    return !!hasSigner && reqConnGen === curConnGen && reqGen === curGen
}

/// Whether a module method is an interactive user-initiated read that should go ahead of
/// background chain-scan chunks on the single-threaded module.
export function isUserReadMethod(method) {
    var m = String(method || "")
    return m === "pre_claim_summary"
        || m === "import_schedule"
        || m === "check_token"
        || m === "token_setup_plan"
        || m === "accounts"
        || m === "token_holdings"
        || m === "list"
        || m === "show"
        || m === "claim_call"
        || m === "claim_call_to"
        || m === "private_claim_call"
        || m === "private_claim_check"
        || m === "resolve_name"
}

/// Whether a synchronous wallet-folder call (open/close/start) is actively occupying the module
/// thread. A background pending send (`walletSendJob` once started, or `walletPrivateJob`) runs
/// on a worker thread and MUST NOT pause the chain scan: its poll and the scan take turns instead.
export function isBlockingWalletWrite(busy, activeSigner, walletSendJob, walletPrivateJob) {
    if (!busy || activeSigner !== "wallet") return false
    if (walletPrivateJob && walletPrivateJob.job) return false
    if (walletSendJob && walletSendJob.job && !walletSendJob.pendingStart) return false
    return true
}

/// Whether the background chain scan should defer starting its next chunk so user-requested reads,
/// synchronous wallet calls, or a due/in-flight pending-send poll go first.
export function shouldPauseScan(walletWriting, userReadsInFlight, pendingPollActive) {
    return !!(walletWriting || (Number(userReadsInFlight) || 0) > 0 || pendingPollActive)
}

/// Turn-taking priority between interactive user reads, pending-send status polls, and chain scan
/// chunks (Job N #3):
/// 1. User reads (or synchronous wallet calls) first -> `"wait"`.
/// 2. Pending-send poll second (when due and nothing is in flight) -> `"poll"`.
/// 3. One scan chunk third (when catching up or a tick was deferred) -> `"scan"`.
/// 4. Otherwise `"idle"`.
export function nextBackgroundTurn(state) {
    var s = state || {}
    if ((Number(s.userReadsInFlight) || 0) > 0 || !!s.walletWriting) return "wait"
    if (s.pendingPollInFlight || s.scanBusy) return "wait"
    if (s.pendingPollDue) return "poll"
    if (s.chainOpen && s.scanStarted && (!s.scanDone || !!s.scanDeferred)) return "scan"
    return "idle"
}

/// Decision when the steady-state tip-following timer fires (every `SCAN_FOLLOW_INTERVAL_MS` = 30 s,
/// whether a wallet is open or closed):
/// - If disconnected or a discover call is already running, do nothing (`run: false, defer: false`).
/// - If paused by a synchronous wallet call, in-flight user read, or pending-send poll, defer
///   (`run: false, defer: true`) so `scanResumeAction` / turn-taking triggers it right after.
/// - Otherwise run `discoverOnce()` now (`run: true, defer: false`).
export function scanTimerAction(state) {
    var s = state || {}
    if (!s.chainOpen || s.scanBusy) return { run: false, defer: false }
    if (shouldPauseScan(s.walletWriting, s.userReadsInFlight, s.pendingPollActive)) return { run: false, defer: true }
    return { run: true, defer: false }
}

/// Decision when a user read finishes, a pending-send poll finishes, or `walletWriting` ends:
/// resume scanning whenever the initial scan is still catching up (`!scanDone`) OR a tip-follow
/// tick was deferred (`scanDeferred`), so tip-following never stalls with a wallet open or while
/// a claim is pending.
export function scanResumeAction(state) {
    var s = state || {}
    if (!s.chainOpen || !s.scanStarted || s.scanBusy) return "none"
    if (shouldPauseScan(s.walletWriting, s.userReadsInFlight, s.pendingPollActive)) return "none"
    if (!s.scanDone || !!s.scanDeferred) return "next"
    return "none"
}

/// Whether opening a wallet folder needs to reset scan state: never restart a scan that already
/// ran on the same network/program; reset only when switching to a different network or program.
export function shouldResetScanOnOpen(prevNet, nextNet, scanAlreadyRan) {
    if (!prevNet || !nextNet) return !scanAlreadyRan
    var same = String(prevNet.rpc || "") === String(nextNet.rpc || "")
        && String(prevNet.chain_id || "") === String(nextNet.chain_id || "")
        && String(prevNet.zone_id || "") === String(nextNet.zone_id || "")
        && String(prevNet.program || "") === String(nextNet.program || "")
    if (same) return false
    return true
}

// ── Job I: Slow-network send survival, sheet transitions, and immediate refresh ──────────

/// Poll interval backoff for background wallet-folder sends: fast initially so the submitted
/// transaction id appears at once, then backs off to every 15 s with no time limit.
export function walletSendPollInterval(elapsedMs) {
    var ms = Math.max(0, Number(elapsedMs) || 0)
    if (ms < 30000) return 3000
    if (ms < 90000) return 5000
    if (ms < 180000) return 10000
    return 15000
}

/// Parse a raw sequencer `"Account <acct> nonce <n> is already pending"` error (never shown raw).
/// Returns `{ account, nonce, message }` or `null` for unrelated errors.
export function parseAlreadyPendingError(raw, fallbackAccount) {
    var text = String(raw || "")
    if (!/already\s+pending/i.test(text) || !/\bnonce\b/i.test(text)) return null
    var acctMatch = text.match(/\baccount\s+([A-Za-z0-9]+)/i)
    var nonceMatch = text.match(/\bnonce\s+(\d+)/i)
    var acct = acctMatch && acctMatch[1] && !/^nonce$/i.test(acctMatch[1])
        ? acctMatch[1]
        : clean(String(fallbackAccount || "")).trim()
    var who = acct ? short(base58Of(acct)) : "your account"
    return {
        account: acct || "",
        nonce: nonceMatch ? Number(nonceMatch[1]) : null,
        message: "An earlier transaction from " + who + " is still waiting for the network. Vest will continue when it lands."
    }
}

/// Map a raw error through `parseAlreadyPendingError` so `"nonce … already pending"` never shows raw.
export function mapAlreadyPendingError(raw, fallbackAccount) {
    var parsed = parseAlreadyPendingError(raw, fallbackAccount)
    if (parsed) return parsed.message
    return clean(String(raw || ""))
}

/// Whether `walletSendJob` is currently pending for `account` (or for any account if `account` is empty).
export function walletSendPendingForAccount(walletSendJob, account) {
    if (!walletSendJob || (!walletSendJob.job && !walletSendJob.pendingStart)) return false
    var target = normalizeAccountKey(account)
    if (!target) return true
    var s = normalizeAccountKey(walletSendJob.signer || "")
    var o = normalizeAccountKey(walletSendJob.owner || "")
    if (!s && !o) return true
    return s === target || o === target
}

/// Heading for the claim / token set-up sheet (Item D):
/// once set-up lands and transitions to the claim sheet, reads
/// `"Your <token> account is set up. Claim <amount>?"`.
export function claimSheetHeading(confirm) {
    if (!confirm) return ""
    if (confirm.needsHolding) return confirm.offer ? (confirm.offer.title || "") : ""
    var action = confirm.isPrivate
        ? "Claim " + (confirm.amountDisplay || "") + " privately?"
        : "Claim " + (confirm.amountDisplay || "") + "?"
    if (confirm.setupJustDone) {
        var label = clean(confirm.setupJustDone.label || confirm.tokenName || "token").trim() || "token"
        return "Your " + label + " account is set up. " + action
    }
    return action
}

/// Button & status visibility on the token set-up / claim sheet while a send or earlier pending
/// transaction is in flight:
/// - No button that sends again while one is pending for the same account.
/// - Shows `"Close"` instead of `"Don't claim"` while pending so closing never says `"Nothing was sent."`.
export function ataSetupSheetActionState(confirm, walletSendJob, walletPrivateJob, claimRequest) {
    var c = confirm || null
    var needsHolding = !!(c && c.needsHolding)
    var pendingForAcct = !!(c && c.walletSigner && walletSendPendingForAccount(walletSendJob, c.feePayer || c.ownerBase58 || ""))
    var sendingSetup = !!(walletSendJob && walletSendJob.kind === "add_token")
    var sendingClaim = !!(walletSendJob && walletSendJob.kind === "claim" && c && String(c.id) === String(walletSendJob.scheduleId || ""))
    var privateSent = !!(walletPrivateJob && walletPrivateJob.job && c && String(c.id) === String(walletPrivateJob.scheduleId || "") && clean(String(walletPrivateJob.txHash || "")).trim() !== "")
    var namesSentWaiting = !!(claimRequest && isSentWaiting(claimRequest))
    var alreadyPending = !!(c && c.pendingAlreadyLine)
    var hasSubmittedTx = !!(walletSendJob && walletSendJob.txHash && String(walletSendJob.txHash).trim() !== "") || privateSent || namesSentWaiting
    var pendingSetup = needsHolding && (sendingSetup || pendingForAcct || alreadyPending || namesSentWaiting)
    var pendingClaim = !needsHolding && (sendingClaim || privateSent || pendingForAcct || alreadyPending || namesSentWaiting)
    return {
        sendingSetup: sendingSetup,
        sendingClaim: sendingClaim,
        privateSent: privateSent,
        namesSentWaiting: namesSentWaiting,
        pendingSetup: pendingSetup,
        pendingClaim: pendingClaim,
        hasSubmittedTx: hasSubmittedTx,
        showSetupButton: needsHolding && !(c && c.ataFallback) && !pendingSetup,
        showConfirmClaimButton: !needsHolding && !pendingClaim,
        showCloseButton: pendingSetup || pendingClaim,
        showDontClaimButton: !(pendingSetup || pendingClaim)
    }
}

/// Result line when the user presses `"Don't claim"` (Item E):
/// `"Nothing was sent."` ONLY when nothing was sent in this sheet; if the token account set-up was
/// sent in this sheet, says `"Your <token> account was set up (transaction <short>). The claim was not sent."`.
export function cancelClaimResultLine(opts) {
    var o = opts || {}
    if (o.setupSent) {
        var label = clean(o.tokenLabel || "token").trim() || "token"
        var tx = clean(o.setupTx || "").trim()
        var txPart = tx !== "" ? " (transaction " + short(tx) + ")" : ""
        return "Your " + label + " account was set up" + txPart + ". The claim was not sent."
    }
    if (o.hadRequest) return "Nothing was sent. The request in Names Wallet was withdrawn."
    return "Nothing was sent."
}

/// Live elapsed wait line under Check claim (Item F): shows what it is doing and elapsed time.
export function checkClaimWaitLine(startedAt, nowMs, label) {
    var what = clean(label || "Checking the fee on the network…").trim()
    if (!what) what = "Checking the fee on the network…"
    return what + " Elapsed: " + formatElapsed(startedAt, nowMs) + "."
}

/// Wallet-folder status line covering opening, encrypted unlock, and open states (Item G).
export function walletFolderStatusFromState(walletOpening, walletOpen, accountsLoaded, accountCount) {
    if (walletOpening) return "Opening…"
    return walletFolderStatusLine(walletOpen, accountsLoaded, accountCount)
}

/// Immediately apply a confirmed claim result to the local `schedules` list so the schedule's own
/// rows update at once (no leftover "Ready to claim / Claimed 0 / Check claim" while `list` refreshes).
export function applyClaimResultToSchedules(schedules, scheduleId, claimResult, nativeDecimals) {
    var sid = String(scheduleId == null ? "" : scheduleId)
    var res = claimResult || {}
    if (!Array.isArray(schedules) || sid === "") return schedules || []
    var dec = nativeDecimals !== undefined && nativeDecimals !== null ? nativeDecimals : 0
    return schedules.map(function(s) {
        if (!s || String(s.id) !== sid) return s
        var prevClaimed = norm(s.claimed || "0")
        var total = norm(s.total || "0")
        var rawDelta = res.amount !== undefined && res.amount !== null && String(res.amount) !== ""
            ? String(res.amount)
            : (res.fallbackAmount !== undefined && res.fallbackAmount !== null && String(res.fallbackAmount) !== ""
                ? String(res.fallbackAmount) : "")
        var delta = rawDelta !== "" ? norm(rawDelta) : ""
        var nextClaimed = res.claimed_total !== undefined && res.claimed_total !== null && String(res.claimed_total) !== ""
            ? norm(String(res.claimed_total))
            : (delta !== "" ? fromLimbs(addLimbs(limbs(prevClaimed), limbs(delta))) : prevClaimed)
        if (above(nextClaimed, total) && above(total, "0")) nextClaimed = total
        var actuallyDelta = above(nextClaimed, prevClaimed) ? subBig(nextClaimed, prevClaimed) : (delta || "0")
        var prevClaimable = norm(s.claimable || "0")
        var nextClaimable = res.claimable !== undefined && res.claimable !== null && String(res.claimable) !== ""
            ? norm(String(res.claimable))
            : (above(prevClaimable, actuallyDelta) ? subBig(prevClaimable, actuallyDelta) : "0")
        if (norm(nextClaimed) === total) nextClaimable = "0"
        var nextLocked = res.locked !== undefined && res.locked !== null && String(res.locked) !== ""
            ? norm(String(res.locked))
            : (norm(nextClaimed) === total ? "0" : norm(s.locked || "0"))
        var claimedDisplay = res.claimed_total_display
            ? trimModuleDisplayAmount(String(res.claimed_total_display), s.decimals)
            : formatDisplayAmount(nextClaimed, s, dec)
        var claimableDisplay = res.claimable_display
            ? trimModuleDisplayAmount(String(res.claimable_display), s.decimals)
            : formatDisplayAmount(nextClaimable, s, dec)
        var lockedDisplay = res.locked_display
            ? trimModuleDisplayAmount(String(res.locked_display), s.decimals)
            : (norm(nextClaimed) === total ? formatDisplayAmount("0", s, dec) : (s.locked_display || formatDisplayAmount(nextLocked, s, dec)))
        var next = Object.assign({}, s, {
            claimed: nextClaimed,
            claimed_display: claimedDisplay,
            claimable: nextClaimable,
            claimable_display: claimableDisplay,
            locked: nextLocked,
            locked_display: lockedDisplay
        })
        if (isFullyClaimed(next)) {
            next.status = "fully claimed"
        }
        return next
    })
}

/// Remove entries from the `"New: N schedule"` scan banner once the matching schedule is fully
/// claimed or closed (Item H), clear completely in read-only view (`hasSigner === false`), keep
/// only schedules involving the open wallet (`accounts` / `sc.mine`), and deduplicate entries
/// (Job O #3).
export function pruneNewFound(newFound, schedules, hasSigner, accounts) {
    if (hasSigner === false) return []
    var list = Array.isArray(newFound) ? newFound : []
    var all = Array.isArray(schedules) ? schedules : []
    if (!list.length) return []
    var acctKeys = {}
    var hasAcctKeys = false
    if (Array.isArray(accounts)) {
        for (var a = 0; a < accounts.length; a++) {
            var acct = accounts[a]
            if (!acct) continue
            var k = normalizeAccountKey(acct.base58 || acct.id || acct.account || "")
            if (k) { acctKeys[k] = true; hasAcctKeys = true }
        }
    }
    var objInvolvesWallet = function(obj) {
        if (!obj) return false
        if (hasAcctKeys) {
            var roles = [obj.beneficiary, obj.creator, obj.cancel_authority, obj.milestone_authority]
            for (var r = 0; r < roles.length; r++) {
                var rk = normalizeAccountKey(roles[r] || "")
                if (rk && acctKeys[rk]) return true
            }
            return false
        }
        if (obj.mine && typeof obj.mine === "object") {
            return !!(obj.mine.beneficiary || obj.mine.creator || obj.mine.cancel_authority || obj.mine.milestone_authority)
        }
        return hasSigner !== true
    }
    var seen = {}
    return list.filter(function(item) {
        if (!item) return false
        var itemId = item.id !== undefined && item.id !== null ? String(item.id) : ""
        var itemAddr = normalizeAccountKey(item.address_base58 || item.address || "")
        var dedupKey = itemAddr || itemId
        if (dedupKey) {
            if (seen[dedupKey]) return false
            seen[dedupKey] = true
        }
        var matched = null
        for (var i = 0; i < all.length; i++) {
            var sc = all[i]
            if (!sc) continue
            var sameById = itemId !== "" && String(sc.id) === itemId
            var sameByAddr = itemAddr !== "" && normalizeAccountKey(sc.address_base58 || sc.address || "") === itemAddr
            if (sameById || sameByAddr) {
                matched = sc
                break
            }
        }
        if (matched) {
            if (isFullyClaimed(matched) || isClosed(matched)) return false
            if (hasSigner === true || hasAcctKeys) return objInvolvesWallet(matched)
            return true
        }
        if (hasAcctKeys) {
            var hasRoleField = !!(item.beneficiary || item.creator || item.cancel_authority || item.milestone_authority)
            if (item.beneficiary || item.cancel_authority || item.milestone_authority) {
                return objInvolvesWallet(item)
            }
            if (all.length > 0) return false
            return hasRoleField ? objInvolvesWallet(item) : false
        }
        if (hasSigner === true && all.length > 0) return false
        return true
    })
}

/// Merge incoming `discover` `"new"` items into `prevNewFound` only when the current signer's list
/// has already loaded (`listLoadedOnce`), the connection generation matches (`cGen === connGen`),
/// a signer is open (`hasSigner`), and the item is not already present as a beneficiary schedule in
/// `schedules`. Prevents false `"New:"` banners on signer open, switch, or restart.
export function mergeNewFound(prevNewFound, incomingNew, schedules, opts) {
    var prev = toList(prevNewFound)
    var o = opts || {}
    var all = toList(schedules)
    if (o.hasSigner !== true || o.cGen !== o.connGen || o.listLoadedOnce !== true) {
        return pruneNewFound(prev, all, o.hasSigner, o.activeSignerAccounts)
    }
    var inc = toList(incomingNew).filter(function(item) {
        if (!item) return false
        var itemId = item.id !== undefined && item.id !== null ? String(item.id) : ""
        var itemAddr = normalizeAccountKey(item.address_base58 || item.address || "")
        for (var i = 0; i < all.length; i++) {
            var sc = all[i]
            if (!sc) continue
            var sameById = itemId !== "" && String(sc.id) === itemId
            var sameByAddr = itemAddr !== "" && normalizeAccountKey(sc.address_base58 || sc.address || "") === itemAddr
            if ((sameById || sameByAddr) && sc.mine && sc.mine.beneficiary) {
                return false
            }
        }
        return true
    })
    return pruneNewFound(prev.concat(inc), all, o.hasSigner, o.activeSignerAccounts)
}

// ── Job J: Check-token elapsed, sheet scroll anchoring, instant import, holdings & intro ──

/// Live elapsed wait line on the Add token sheet while `token_setup_plan` checks the chain.
export function checkTokenWaitLine(startedAt, nowMs) {
    return checkClaimWaitLine(startedAt, nowMs, "Checking the token on the network…")
}

/// Adjust scroll `contentY` when items above an open schedule sheet grow or shrink by `deltaY`,
/// keeping the open sheet and its action button stationary on screen. Returns null when unchanged.
export function anchoredScrollY(contentY, deltaY, viewHeight, contentHeight) {
    var d = Number(deltaY)
    if (!isFinite(d) || Math.abs(d) < 0.5) return null
    var y = Number(contentY) || 0
    var maxY = Math.max(0, (Number(contentHeight) || 0) - (Number(viewHeight) || 0))
    var target = Math.max(0, Math.min(y + d, maxY))
    return Math.abs(target - y) >= 0.5 ? target : null
}

/// Find an existing schedule row matching a pasted schedule code (`<addr>` or `<addr> token:<tok>`),
/// by normalized `address_base58`, `address`, or `id`. Returns `null` when not in `schedules`.
export function findScheduleByCode(schedules, codeInput) {
    var list = Array.isArray(schedules) ? schedules : []
    var parsed = parseScheduleCode(codeInput)
    var key = normalizeAccountKey(parsed && parsed.ok ? parsed.account : codeInput)
    if (!key) return null
    for (var i = 0; i < list.length; i++) {
        var s = list[i]
        if (!s) continue
        if (normalizeAccountKey(s.address_base58 || "") === key
                || normalizeAccountKey(s.address || "") === key
                || normalizeAccountKey(s.id !== undefined && s.id !== null ? String(s.id) : "") === key) {
            return s
        }
    }
    return null
}

/// Normalize an imported or read-only schedule row for the active signer state.
/// When no signer is connected (`hasSigner === false`), a schedule has no wallet-assigned number
/// yet, so it must carry `read_only: true` and use its base58 address as `id` (never numeric `0`).
export function normalizeRowForSigner(rawRow, hasSigner) {
    if (!rawRow || typeof rawRow !== "object") return rawRow
    var adapted = fromModule(rawRow)
    if (hasSigner === false || adapted.read_only === true) {
        var addrB58 = String(adapted.address_base58 || base58Of(adapted.address || "")).trim()
        var nextId = addrB58 !== "" ? addrB58 : (adapted.id !== undefined && adapted.id !== null ? adapted.id : "")
        return Object.assign({}, adapted, { read_only: true, id: nextId })
    }
    return adapted
}

/// Plain-words result line after `import_schedule` adds a schedule by code.
/// Shows the on-chain schedule id (`chain_id`) when known, or only the short code
/// (`"Added schedule Epwu5K…2Mnj."`) when the chain id is not known yet — never the local id.
export function importResultLine(reply, inserted, fallbackCode, hasSigner) {
    var r = reply || {}
    var row = inserted || r
    var shortCode = scheduleCodeShort(
        (inserted && (inserted.address_base58 || inserted.address))
        || r.address_base58
        || (r.schedule && (r.schedule.address_base58 || r.schedule.address))
        || fallbackCode
    )
    var earlier = isEarlier(row) || isEarlier(r) ? " · " + EARLIER_VEST : ""
    var num = scheduleNumber(inserted)
    if (num === "" || num === undefined || num === null) num = scheduleNumber(r)
    if (num === "" || num === undefined || num === null) num = scheduleNumber(r.schedule)
    var text = num !== undefined && num !== null ? String(num).trim() : ""
    var numberKnown = text !== "" && !HEX.test(text) && !(BASE58.test(text) && text.length >= 32)
    if (!numberKnown) {
        return shortCode
            ? "Added schedule " + shortCode + earlier + "."
            : "Added schedule" + earlier + "."
    }
    return "Added schedule " + text + (shortCode ? " · " + shortCode : "") + earlier + "."
}

/// Insert or update a single schedule row (from `import_schedule`) in `schedules` immediately so
/// the row appears before a full `list()` refresh completes. Never mutates or reorders a schedule
/// that is already in the list (`already_in_list`) and never overwrites a read-only schedule's id
/// with a bogus numeric `0`.
export function upsertScheduleRow(schedules, rawRow, hasSigner) {
    var list = Array.isArray(schedules) ? schedules.slice() : []
    if (!rawRow || typeof rawRow !== "object") return list
    var adapted = hasSigner === false ? normalizeRowForSigner(rawRow, false) : fromModule(rawRow)
    var rowId = adapted.id !== undefined && adapted.id !== null ? String(adapted.id) : ""
    var rowAddr = normalizeAccountKey(adapted.address_base58 || adapted.address || "")
    var replaced = false
    for (var i = 0; i < list.length; i++) {
        var cur = list[i]
        if (!cur) continue
        var sameId = rowId !== "" && String(cur.id) === rowId
        var sameAddr = rowAddr !== "" && normalizeAccountKey(cur.address_base58 || cur.address || "") === rowAddr
        if (sameId || sameAddr) {
            if (rawRow.already_in_list === true) return list
            if (cur.read_only === true && (adapted.read_only === true || rowId === "0")) return list
            list[i] = adapted
            replaced = true
            break
        }
    }
    if (!replaced) list.push(adapted)
    return list
}

/// Status line for token holdings on the Paying out page: shows a small `"Updating…"` note when
/// refreshing over last-known holdings, and `"Reading tokens held by your accounts…"` only on the
/// first load before any holdings are known.
export function tokenHoldingsStatusLine(loading, loaded, error) {
    if (loading) return loaded ? "Updating…" : "Reading tokens held by your accounts…"
    if (error) {
        var cleaned = clean(error).trim()
        return cleaned === USER_READ_TIMEOUT_LINE ? USER_READ_TIMEOUT_LINE : ("Couldn't read token holdings: " + cleaned)
    }
    return ""
}

/// Intro line on the Add token sheet: pre-check explains the 1-transaction set-up; once the check
/// finds an existing account (`alreadyReady`), omit it so it is never repeated.
export function addTokenIntroLine(view) {
    if (view && view.alreadyReady) return ""
    return "Paste the token's definition address. Vest checks it on the chain and sets up your fixed receive account for it in 1 transaction."
}

// ── Job K: Multi-owner Tokens list, pending note on schedule, stale status clear, Add by code ──

/// Format a holding amount for Settings → Tokens lines: strips redundant trailing token name when
/// the line already names the token ("250 Names" → "250"), keeping units when unlisted ("250 base units").
function settingsAmountOnly(holding, tokLabel) {
    var bal = String((holding && holding.balance) || "0")
    var disp = (holding && holding.balance_display) ? String(holding.balance_display) : tokenAmountOf(bal, holding)
    var suffix = tokLabel ? " " + tokLabel : ""
    if (suffix && disp.length > suffix.length && disp.slice(disp.length - suffix.length) === suffix)
        return disp.slice(0, disp.length - suffix.length)
    return disp
}

/// Settings → Tokens account lines for one token row (from `payTokenChoices`), listing EVERY
/// fixed account (with its owner) and EVERY ordinary account in the wallet for that token.
/// Example:
/// - "Names · held by D…: 250 (fixed account BsYQ…)"
/// - "held by R…: 180 (fixed account EZ66…)"
/// Never says "holds" / "held" at 0 balance (says "set up, empty").
export function settingsTokenAccountLines(tokenRow, names, allHoldings) {
    if (!tokenRow) return []
    var defB58 = String(tokenRow.definition || base58Of(tokenRow.definition_hex || "")).trim()
    var tokLabel = tokenNameOf(tokenRow) || short(defB58)
    var atas = toList(tokenRow.ataHoldings)
    var ords = toList(tokenRow.ordinaryHoldings)
    // When `allHoldings` (top-level `root.tokenHoldings`) is passed, read directly from it so
    // Qt/QML Repeater `modelData` proxy conversion can never strip nested arrays or owner fields.
    var rawAll = toList(allHoldings)
    if (rawAll.length > 0 && defB58 !== "") {
        var directAtas = []
        var directOrds = []
        for (var k = 0; k < rawAll.length; k++) {
            var item = rawAll[k]
            if (!item) continue
            var itemDef = String(item.definition || base58Of(item.definition_hex || "")).trim()
            if (itemDef !== defB58) continue
            if (item.is_ata) directAtas.push(item)
            else directOrds.push(item)
        }
        if (directAtas.length >= atas.length) atas = directAtas
        if (directOrds.length >= ords.length) ords = directOrds
    }
    // Backwards-compatible fallback when a caller constructs a synthetic tokenRow without arrays.
    if (!atas.length && tokenRow.hasAtaHolding && tokenRow.ataAccountBase58) {
        atas = [{
            account: tokenRow.ataAccount || tokenRow.ataAccountBase58,
            account_base58: tokenRow.ataAccountBase58,
            owner: tokenRow.ataOwner || tokenRow.owner || "",
            owner_base58: tokenRow.ataOwnerBase58 || tokenRow.owner_base58 || "",
            balance: tokenRow.ataBalance || "0",
            balance_display: tokenRow.ataBalanceDisplay || "",
            name: tokenRow.name || "",
            symbol: tokenRow.symbol || "",
            decimals: tokenRow.decimals,
            is_ata: true
        }]
    }
    if (!ords.length && tokenRow.hasHolding && tokenRow.holdingAccountBase58) {
        ords = [{
            account: tokenRow.holdingAccount || tokenRow.holdingAccountBase58,
            account_base58: tokenRow.holdingAccountBase58,
            balance: tokenRow.balance || "0",
            balance_display: tokenRow.balance_display || "",
            name: tokenRow.name || "",
            symbol: tokenRow.symbol || "",
            decimals: tokenRow.decimals,
            is_ata: false
        }]
    }
    var lines = []
    for (var i = 0; i < atas.length; i++) {
        var a = atas[i]
        var ownerRaw = a.owner_base58 || base58Of(a.owner || "")
        var ownerLabel = ownerRaw ? labelled(a.owner || ownerRaw, names) : "unknown owner"
        var acctShort = short(a.account_base58 || base58Of(a.account || ""))
        var prefix = lines.length === 0 ? tokLabel + " · " : ""
        if (above(String(a.balance || "0"), "0")) {
            lines.push(prefix + "held by " + ownerLabel + ": " + settingsAmountOnly(a, tokLabel) + " (fixed account " + acctShort + ")")
        } else {
            lines.push(prefix + ownerLabel + ": set up, empty (fixed account " + acctShort + ")")
        }
    }
    for (var j = 0; j < ords.length; j++) {
        var h = ords[j]
        var acctLabel = labelled(h.account || h.account_base58, names)
        var ordPrefix = lines.length === 0 ? tokLabel + " · " : ""
        if (above(String(h.balance || "0"), "0")) {
            lines.push(ordPrefix + "held by " + acctLabel + ": " + settingsAmountOnly(h, tokLabel) + " (ordinary account)")
        } else {
            lines.push(ordPrefix + acctLabel + ": set up, empty (ordinary account)")
        }
    }
    if (lines.length === 0) return ["Not set up yet"]
    return lines
}

/// Detail line for a token row on the Paying out picker when tokens sit in fixed account(s):
/// shows the real balance or "set up, empty" at 0 (never "holds" at 0).
export function payTokenChoiceDetail(row) {
    if (!row) return ""
    if (row.hasHolding) {
        if (!above(String(row.balance || "0"), "0")) return "Set up, empty"
        return row.balance_display || tokenAmountOf(row.balance, row)
    }
    if (row.hasAtaHolding) {
        if (!above(String(row.ataBalance || "0"), "0")) return "Fixed account · set up, empty"
        return "Fixed account · " + (row.ataBalanceDisplay || tokenAmountOf(row.ataBalance, row))
    }
    return "Not set up yet"
}

/// One-line note shown on a schedule right next to a greyed button while a wallet-folder send
/// (set-up, claim, transfer, cancel, etc.) or private-claim proof is pending and blocks actions.
export function schedulePendingSendNote(s, walletSendJob, walletPrivateJob) {
    if (walletSendJob && (walletSendJob.job || walletSendJob.pendingStart)) {
        var kind = String(walletSendJob.kind || "")
        var tx = clean(String(walletSendJob.txHash || "")).trim()
        var blk = Number(walletSendJob.includedBlock) || 0
        var what = kind === "add_token" ? "Set-up"
            : kind === "claim" ? "Claim"
            : kind === "transfer" ? "Transfer"
            : kind === "cancel" ? "Cancel"
            : kind === "make_irrevocable" ? "Update"
            : kind === "signal_milestone" ? "Milestone unlock"
            : "Transaction"
        if (tx !== "" && blk > 0) {
            return what + " included in block " + grouped(blk) + " (not final yet) · transaction " + short(tx) + ". Vest keeps checking."
        }
        if (tx !== "") {
            return what + " sent · transaction " + short(tx) + " · waiting for the network. Vest continues by itself."
        }
        return what + " in progress · preparing and signing… Vest continues by itself."
    }
    if (walletPrivateJob && walletPrivateJob.job) {
        var ptx = clean(String(walletPrivateJob.txHash || "")).trim()
        var pblk = Number(walletPrivateJob.includedBlock) || 0
        if (ptx !== "" && pblk > 0) {
            return "Private claim included in block " + grouped(pblk) + " (not final yet) · transaction " + short(ptx) + ". Vest keeps checking."
        }
        if (ptx !== "") {
            return "Private claim sent · transaction " + short(ptx) + " · waiting for the network. Vest continues by itself."
        }
        return "Private claim proving on this computer… Vest continues by itself."
    }
    return ""
}

/// Whether a transient status line (such as "…Checking the claim…") should be cleared once
/// the follow-up claim check has finished and the claim sheet opens.
export function shouldClearClaimCheckStatus(resultText, resultBad) {
    if (resultBad) return true
    return /Checking the claim/i.test(String(resultText || ""))
}

/// Convert a JS array OR a Qt/QML QVariantList (array-like with `.length` where `Array.isArray`
/// can return `false` inside QV4) into a plain JS Array.
function toList(v) {
    if (!v) return []
    if (Array.isArray(v)) return v
    if (typeof v === "object" && typeof v.length === "number" && v.length >= 0) {
        var out = []
        for (var i = 0; i < v.length; i++) out.push(v[i])
        return out
    }
    return []
}

/// Cache key for the per-beneficiary destination read (`token_setup_plan`) of schedule `s`.
export function receiverDestKey(s) {
    if (!s || isNative(s.token)) return ""
    var ben = base58Of(s.beneficiary || "")
    var tok = base58Of(s.token_base58 || s.token || "")
    if (!ben || !tok) return ""
    return ben + ":" + tok
}

/// Whether the authoritative per-beneficiary destination read for schedule `s` has answered.
/// For current-deployment token schedules this waits on `destPlan` (`token_setup_plan`, the exact
/// same chain read as the confirmation sheet) so the detail page shows `"Checking your wallet for
/// a <token> account…"` instead of falsely claiming `"You don't have a <token> account yet."`.
export function isDestPlanLoaded(s, destPlan, holdingsLoaded) {
    if (!s || isNative(s.token) || isEarlier(s)) return !!holdingsLoaded
    return !!(destPlan && destPlan.loaded === true)
}

/// Error text for the destination read of schedule `s`, or `""` while loading / ok.
export function destPlanError(s, destPlan, holdingsError) {
    if (!s || isNative(s.token) || isEarlier(s)) return String(holdingsError || "")
    if (destPlan && !destPlan.loaded && destPlan.error) return String(destPlan.error)
    return ""
}

/// Combine `holdings` with the authoritative per-beneficiary `destPlan` (`token_setup_plan` reply)
/// so the schedule detail page always agrees with the confirm sheet.
export function holdingsWithDestPlan(s, holdings, destPlan) {
    var list = toList(holdings)
    if (!s || isNative(s.token) || isEarlier(s)) return list
    if (!destPlan || destPlan.loaded !== true) return []
    var defB58 = base58Of(s.token_base58 || s.token || "")
    var benB58 = base58Of(s.beneficiary || "")
    if (destPlan.ready === true && destPlan.account) {
        var acctB58 = String(destPlan.account || "")
        var acctHex = String(destPlan.account_hex || "")
        var ownerB58 = String(destPlan.owner || benB58)
        var ownerHex = String(destPlan.owner_hex || s.beneficiary || "")
        var isAta = destPlan.is_ata === true
        var bal = destPlan.balance !== undefined && destPlan.balance !== null ? String(destPlan.balance) : "0"
        var auth = {
            account: acctHex || acctB58,
            account_base58: acctB58,
            definition: String(destPlan.definition || defB58),
            definition_hex: String(s.token || ""),
            name: destPlan.name || s.token_name || "",
            symbol: destPlan.symbol || s.symbol || "",
            decimals: destPlan.decimals !== undefined && destPlan.decimals !== null ? destPlan.decimals : s.decimals,
            balance: bal,
            balance_display: destPlan.balance_display ? String(destPlan.balance_display) : "",
            is_ata: isAta,
            owner: isAta ? ownerHex : null,
            owner_base58: isAta ? ownerB58 : null
        }
        var rest = list.filter(function(h) {
            if (!h) return false
            var hB58 = String(h.account_base58 || base58Of(h.account || "")).trim()
            return hB58 !== acctB58
        })
        return [auth].concat(rest)
    }
    // Authoritatively ready=false: exclude any stale holding that would falsely match this beneficiary/token.
    return list.filter(function(h) {
        if (!h) return false
        var hDef = String(h.definition || base58Of(h.definition_hex || "")).trim()
        if (hDef !== defB58) return true
        if (!h.is_ata) return false
        var hOwner = String(h.owner_base58 || base58Of(h.owner || "")).trim()
        return hOwner !== benB58
    })
}

/// Merge a fresh `ready: true` `token_setup_plan` reply into `holdings` so Settings → Tokens and
/// the schedule detail page share the exact same fresh balance after a claim or set-up lands.
export function mergeResolvedHolding(holdings, plan) {
    var list = toList(holdings).slice()
    if (!plan || plan.ready !== true || !plan.account || !plan.definition) return list
    var acctB58 = String(plan.account || "").trim()
    var defB58 = String(plan.definition || "").trim()
    var isAta = plan.is_ata === true
    var bal = plan.balance !== undefined && plan.balance !== null ? String(plan.balance) : "0"
    var balDisp = plan.balance_display ? String(plan.balance_display) : ""
    var ownerB58 = isAta ? String(plan.owner || "").trim() : ""
    var ownerHex = isAta ? String(plan.owner_hex || "").trim() : ""
    var updated = false
    for (var i = 0; i < list.length; i++) {
        var h = list[i]
        if (!h) continue
        var hB58 = String(h.account_base58 || base58Of(h.account || "")).trim()
        var hDef = String(h.definition || base58Of(h.definition_hex || "")).trim()
        if (hB58 === acctB58 && hDef === defB58) {
            list[i] = Object.assign({}, h, {
                balance: bal,
                balance_display: balDisp || h.balance_display || "",
                is_ata: isAta,
                owner: isAta ? (ownerHex || h.owner || null) : null,
                owner_base58: isAta ? (ownerB58 || h.owner_base58 || null) : null
            })
            updated = true
            break
        }
    }
    if (!updated) {
        list.push({
            account: String(plan.account_hex || acctB58),
            account_base58: acctB58,
            definition: defB58,
            definition_hex: "",
            name: plan.name || "",
            symbol: plan.symbol || "",
            decimals: plan.decimals !== undefined ? plan.decimals : null,
            balance: bal,
            balance_display: balDisp,
            is_ata: isAta,
            owner: isAta ? (ownerHex || ownerB58 || null) : null,
            owner_base58: isAta ? (ownerB58 || null) : null
        })
    }
    return list
}

/// Sync loaded entries in `destCache` with fresh balances from `token_holdings` so the detail page
/// and Settings → Tokens always show the same fresh balance after a claim lands.
export function syncDestCacheFromHoldings(destCache, holdings) {
    if (!destCache || typeof destCache !== "object") return {}
    var list = toList(holdings)
    var keys = Object.keys(destCache)
    if (!keys.length) return destCache
    var changed = false
    var out = Object.assign({}, destCache)
    for (var i = 0; i < keys.length; i++) {
        var key = keys[i]
        var entry = destCache[key]
        if (!entry || !entry.loaded) continue
        var parts = key.split(":")
        if (parts.length !== 2) continue
        var benB58 = parts[0]
        var defB58 = parts[1]
        if (entry.ready && entry.account) {
            for (var j = 0; j < list.length; j++) {
                var h = list[j]
                if (!h) continue
                var hB58 = String(h.account_base58 || base58Of(h.account || "")).trim()
                var hDef = String(h.definition || base58Of(h.definition_hex || "")).trim()
                if (hB58 === entry.account && hDef === defB58) {
                    var nextBal = String(h.balance || "0")
                    var nextDisp = String(h.balance_display || "")
                    if (nextBal !== String(entry.balance || "0") || nextDisp !== String(entry.balance_display || "")) {
                        out[key] = Object.assign({}, entry, { balance: nextBal, balance_display: nextDisp })
                        changed = true
                    }
                    break
                }
            }
        } else if (!entry.ready) {
            var fakeSched = { beneficiary: benB58, token: defB58, token_base58: defB58 }
            var found = findTokenHoldingForSchedule(fakeSched, list)
            if (found) {
                out[key] = Object.assign({}, entry, {
                    ready: true,
                    account: String(found.account_base58 || base58Of(found.account || "")),
                    account_hex: String(found.account || ""),
                    is_ata: !!found.is_ata,
                    owner: String(found.owner_base58 || benB58),
                    owner_hex: String(found.owner || ""),
                    balance: String(found.balance || "0"),
                    balance_display: String(found.balance_display || "")
                })
                changed = true
            }
        }
    }
    return changed ? out : destCache
}

/// Resolve the actual receiving account and fixed-account flag for a Names Wallet public claim
/// sheet from the module's `claim_call` / `claim_call_to` reply `r`. Always prefers the module's
/// resolved destination (`r.to_hex`, `r.ata_account_hex`, `r.to`, `r.ata_account`) over `beneficiary`
/// so the sheet's "Receives" row shows the real destination (the fixed account, or the ordinary
/// account that already holds the token), never the owner when the call pays another account.
export function namesClaimDestination(reply, explicitTo, beneficiary, receiverToken) {
    var r = reply || {}
    var stripPub = function(v) { return String(v || "").trim().replace(/^Public\//, "") }
    var destAccount = stripPub(r.to_hex)
        || stripPub(r.ata_account_hex)
        || stripPub(r.to)
        || stripPub(r.ata_account)
        || stripPub(explicitTo)
        || stripPub(beneficiary)
    var destKey = normalizeAccountKey(destAccount)
    var isAta = !!(r.ata_account && destKey !== "" && destKey === normalizeAccountKey(r.ata_account))
        || !!(r.ata_account_hex && destKey !== "" && destKey === normalizeAccountKey(r.ata_account_hex))
        || !!(receiverToken && receiverToken.isAta && receiverToken.destAccount && destKey !== "" && destKey === normalizeAccountKey(receiverToken.destAccount))
    return { destAccount: destAccount, isAta: isAta }
}

/// Plain-words value for the confirm sheet's "Receives" row:
/// - Private claim: `"<short> (private)"`.
/// - Public token claim to another ordinary account in the open wallet that already holds the
///   token (distinct from the beneficiary/signer and not a fixed ATA): explains why in plain words:
///   `"<acct>: the account in this wallet that already holds <token>"`.
/// - Any other public claim: `"<acct> (public)"`.
export function claimSheetReceivesValue(confirm, names) {
    if (!confirm) return ""
    if (confirm.isPrivate) {
        return short(String(confirm.destAccount || "").replace(/^Private\//, "")) + " (private)"
    }
    var destLabel = labelled(confirm.destAccount, names)
    var destKey = normalizeAccountKey(confirm.destAccount || "")
    var signerKey = normalizeAccountKey(confirm.feePayer || confirm.signerHex || confirm.signer || "")
    if (confirm.isToken && !confirm.isAta && destKey !== "" && signerKey !== "" && destKey !== signerKey) {
        var tok = clean(confirm.tokenName || "").trim() || "this token"
        return destLabel + ": the account in this wallet that already holds " + tok
    }
    return destLabel + " (public)"
}

/// Destination label for `nextLine("claim", { toLabel })`: names the receiving account whenever
/// a public claim lands in a different account than the beneficiary/signer (e.g. an ordinary
/// account in the wallet that already holds the token, or a fixed account), so the result line
/// says `"The tokens are in DSW6CC…Yrck."` instead of `"your account"`.
export function claimResultToLabel(confirm, names) {
    if (!confirm || confirm.isPrivate) return ""
    if (confirm.to) return labelled(confirm.destAccount || confirm.to, names)
    var destKey = normalizeAccountKey(confirm.destAccount || "")
    var signerKey = normalizeAccountKey(confirm.feePayer || confirm.signerHex || confirm.signer || "")
    if (destKey !== "" && signerKey !== "" && destKey !== signerKey) {
        return labelled(confirm.destAccount, names)
    }
    return ""
}

/// Whether the "Add a schedule by code" card is shown on `tab`: shown on every schedule list page
/// (Claimable, Unvested, Paying out) — both in empty states and at the bottom of each list.
export function addScheduleByCodeShown(tab, chainOpen) {
    if (!chainOpen) return false
    var t = String(tab || "")
    return t === "claimable" || t === "unvested" || t === "pay"
}

// ── Job N: Row preservation on rescan, instant wallet switch/close, post-claim selection ──

/// Merge a fresh `list()` schedule array into the currently displayed `prevSchedules`.
/// - When `opts.walletChanged` is true (wallet switched, opened, closed, or network changed):
///   replaces the list completely with `nextSchedules`.
/// - Otherwise (same wallet / same read-only session): updates existing rows in place (matched by
///   `id` or `address_base58`/`address`) and appends new rows. Rows already on screen are ONLY
///   removed when the chain explicitly says they are gone (`opts.removed`) or hidden (`opts.hidden`),
///   never dropped by a rescan or partial list reply.
export function mergeScheduleList(prevSchedules, nextSchedules, opts) {
    var next = toList(nextSchedules)
    var o = opts || {}
    if (o.walletChanged) return next.slice()
    var prev = toList(prevSchedules)
    if (!prev.length) return next.slice()
    var removedKeys = {}
    toList(o.removed).forEach(function(item) {
        var raw = typeof item === "object" && item ? (item.address_base58 || item.address || item.id || "") : item
        var k = normalizeAccountKey(raw)
        if (k) removedKeys[k] = true
    })
    toList(o.hidden).forEach(function(item) {
        if (!item) return
        var k = normalizeAccountKey(item.address_base58 || item.address || "")
        if (k) removedKeys[k] = true
        if (item.id !== undefined && item.id !== null && String(item.id) !== "") removedKeys["id:" + String(item.id)] = true
    })
    var nextById = {}
    var nextByAddr = {}
    var usedNext = {}
    for (var i = 0; i < next.length; i++) {
        var nr = next[i]
        if (!nr) continue
        var nid = nr.id !== undefined && nr.id !== null && String(nr.id) !== "" ? String(nr.id) : ""
        var naddr = normalizeAccountKey(nr.address_base58 || nr.address || "")
        if (nid) nextById[nid] = i
        if (naddr) nextByAddr[naddr] = i
    }
    var out = []
    for (var j = 0; j < prev.length; j++) {
        var pr = prev[j]
        if (!pr) continue
        var pid = pr.id !== undefined && pr.id !== null && String(pr.id) !== "" ? String(pr.id) : ""
        var paddr = normalizeAccountKey(pr.address_base58 || pr.address || "")
        var matchIdx = -1
        if (pid && nextById[pid] !== undefined) matchIdx = nextById[pid]
        else if (paddr && nextByAddr[paddr] !== undefined) matchIdx = nextByAddr[paddr]
        if (matchIdx >= 0) {
            if (!usedNext[matchIdx]) {
                out.push(next[matchIdx])
                usedNext[matchIdx] = true
            }
        } else {
            var isRemoved = (paddr && removedKeys[paddr]) || (pid && removedKeys["id:" + pid])
            if (!isRemoved) out.push(pr)
        }
    }
    for (var k = 0; k < next.length; k++) {
        if (next[k] && !usedNext[k]) out.push(next[k])
    }
    return out
}

/// Immediate schedules to show when opening or switching to a wallet folder:
/// 1. If the module already returned `cachedSchedules` (matching schedules from `vesting-discover*.json`),
///    adapt and use them immediately.
/// 2. Otherwise, relabel `allScannedSchedules` (from the read-only chain scan) against `newAccounts`
///    and keep only schedules involving the new wallet's accounts — never leaving the previous wallet's
///    schedules in the model and never flashing an empty list while matching data exists.
export function schedulesForWalletSwitch(allScannedSchedules, newAccounts, cachedSchedules) {
    var fromMod = toList(cachedSchedules)
    if (fromMod.length > 0) return fromMod.map(fromModule)
    var pool = toList(allScannedSchedules)
    if (!pool.length) return []
    var labeled = relabelSchedulesForWallet(pool, newAccounts)
    return labeled.filter(function(s) {
        return s && s.mine && (s.mine.beneficiary || s.mine.creator || s.mine.cancel_authority || s.mine.milestone_authority)
    })
}

/// Immediate read-only schedule list after closing a wallet folder ("Stop using this folder"):
/// prefers `cachedSchedules` from `close_wallet` (all canonical schedules from `vesting-discover*.json`),
/// else falls back to `allScannedSchedules` with any leftover `mine` wallet filter stripped.
export function readOnlySchedulesFromCache(allScannedSchedules, cachedSchedules) {
    var fromMod = toList(cachedSchedules)
    if (fromMod.length > 0) return fromMod.map(fromModule)
    return toList(allScannedSchedules).map(function(s) {
        if (!s) return s
        return Object.assign({}, s, {
            read_only: true,
            mine_labeled: false,
            mine: { beneficiary: false, creator: false, cancel_authority: false, milestone_authority: false }
        })
    })
}

/// Resolve the currently selected schedule on receiving tabs (`claimable` / `unvested`).
/// Normally picks `recipientId` from `shownSchedules`, falling back to `shownSchedules[0]` when
/// a signer is connected (`hasSigner !== false`). When no signer is connected (`hasSigner === false`),
/// never auto-selects a schedule (returns `null` unless the user explicitly picked one).
/// After a claim lands (`resultAt === "claim"` with `resultFor` matching `recipientId`), keeps
/// the selection on the claimed schedule (even after it moves to Finished / Unvested) so its
/// finished state and result line stay in view with NO other schedule's Check claim button
/// beside it, until the user picks another schedule or closes the result.
export function resolveSelectedSchedule(shownSchedules, recipientSchedules, recipientId, resultAt, resultFor, hasSigner) {
    var shown = toList(shownSchedules)
    var all = toList(recipientSchedules)
    var want = recipientId !== undefined && recipientId !== null && String(recipientId) !== "" ? String(recipientId) : ""
    if (want !== "") {
        for (var i = 0; i < shown.length; i++) {
            if (shown[i] && String(shown[i].id) === want) return shown[i]
        }
        var rFor = resultFor !== undefined && resultFor !== null ? String(resultFor) : ""
        if (String(resultAt || "") === "claim" && rFor !== "" && rFor === want) {
            for (var j = 0; j < all.length; j++) {
                if (all[j] && String(all[j].id) === want) return all[j]
            }
        }
    }
    if (hasSigner === false) return null
    return shown.length ? shown[0] : null
}

// ── Job R #4: Persist and resume Names Wallet requests across a Vest restart ─────────────

/// Serialize an open Names Wallet request (`kind`: `"claim"` | `"setup"` | `"write"` | `"add_token"`)
/// for persistence in `settings.pending_names_request`. Returns `""` when `req` has no request id.
export function serializePendingNamesRequest(kind, req, meta) {
    if (!req || !req.request) return ""
    var k = String(kind || "").trim()
    if (!k) return ""
    var m = meta || {}
    var tx = requestTx(req)
    var st = String(req.state || (tx !== "" ? "sent" : "pending"))
    var out = {
        kind: k,
        request: String(req.request),
        state: st,
        tx: tx
    }
    if (m.id !== undefined && m.id !== null && String(m.id) !== "") out.id = String(m.id)
    if (m.amount) out.amount = String(m.amount)
    if (m.amountDisplay) out.amountDisplay = String(m.amountDisplay)
    if (m.destAccount) out.destAccount = String(m.destAccount)
    if (m.feePayer) out.feePayer = String(m.feePayer)
    if (m.isToken !== undefined) out.isToken = !!m.isToken
    if (m.isAta !== undefined) out.isAta = !!m.isAta
    if (m.tokenName) out.tokenName = String(m.tokenName)
    if (m.to) out.to = String(m.to)
    if (m.allClaimed !== undefined) out.allClaimed = !!m.allClaimed
    if (m.needsAtaSetup !== undefined) out.needsAtaSetup = !!m.needsAtaSetup
    if (m.ataAccount) out.ataAccount = String(m.ataAccount)
    if (m.tokenBase58) out.tokenBase58 = String(m.tokenBase58)
    if (m.actionKind) out.actionKind = String(m.actionKind)
    if (m.what) out.what = String(m.what)
    if (m.targetAt) out.targetAt = String(m.targetAt)
    if (m.targetFor !== undefined && m.targetFor !== null && String(m.targetFor) !== "") out.targetFor = String(m.targetFor)
    if (m.scheduleAddress) out.scheduleAddress = String(m.scheduleAddress)
    if (m.source) out.source = String(m.source)
    if (m.definition) out.definition = String(m.definition)
    if (m.label) out.label = String(m.label)
    if (m.account) out.account = String(m.account)
    if (m.snapshot && typeof m.snapshot === "object") out.snapshot = m.snapshot
    return JSON.stringify(out)
}

/// Serialize an in-flight Names Wallet finality watch (`pendingAction`) into
/// `settings.pending_names_request` so restarting Vest while a Names-signed tx is waiting for
/// inclusion or 6-block finality restores the exact status and keeps the schedule out of Finished.
export function serializePendingNamesAction(pa) {
    if (!pa || !pa.tx || String(pa.tx).trim() === "") return ""
    var kind = String(pa.kind || "").trim()
    if (!kind) return ""
    var out = {
        phase: "finality",
        kind: kind,
        tx: String(pa.tx).trim(),
        at: String(pa.at || ""),
        id: pa.scheduleId !== undefined && pa.scheduleId !== null ? String(pa.scheduleId) : "",
        scheduleAddress: String(pa.scheduleAddress || ""),
        includedBlock: Number(pa.includedBlock) || 0,
        confirmations: Number(pa.confirmations) || 0,
        finalityDepth: Number(pa.finalityDepth) > 0 ? Number(pa.finalityDepth) : TX_FINALITY_DEPTH,
        startedAt: Number(pa.startedAt) || 0,
        submittedAt: Number(pa.submittedAt) || Number(pa.startedAt) || 0,
        includedAt: Number(pa.includedAt) || 0,
        lastAdvancedAt: Number(pa.lastAdvancedAt) || Number(pa.submittedAt) || Number(pa.startedAt) || 0,
        isPrivate: !!pa.isPrivate,
        detached: !!pa.detached,
        nextWaiting: String(pa.nextWaiting || "")
    }
    var copyFields = [
        "amount", "amountDisplay", "destAccount", "feePayer", "tokenName", "to",
        "ataAccount", "tokenBase58", "actionKind", "what", "targetAt", "targetFor",
        "source", "definition", "label", "account"
    ]
    for (var i = 0; i < copyFields.length; i++) {
        var k = copyFields[i]
        if (pa[k]) out[k] = String(pa[k])
    }
    if (pa.isToken !== undefined) out.isToken = !!pa.isToken
    if (pa.isAta !== undefined) out.isAta = !!pa.isAta
    if (pa.allClaimed !== undefined) out.allClaimed = !!pa.allClaimed
    if (pa.needsAtaSetup !== undefined) out.needsAtaSetup = !!pa.needsAtaSetup
    if (pa.snapshot && typeof pa.snapshot === "object") out.snapshot = pa.snapshot
    return JSON.stringify(out)
}

/// Parse `settings.pending_names_request` JSON string, returning a normalized object or `null`.
/// Accepts both pending Names Wallet requests (`phase: "request"`, with `request` id) and
/// sent-but-not-final transactions (`phase: "finality"`, with `tx` hash).
export function parsePendingNamesRequest(raw) {
    var text = String(raw == null ? "" : raw).trim()
    if (text === "") return null
    var parsed = null
    try { parsed = JSON.parse(text) } catch (error) { return null }
    if (!parsed || typeof parsed !== "object") return null
    var phase = String(parsed.phase || "request").trim()
    var reqId = String(parsed.request || "").trim()
    var kind = String(parsed.kind || "").trim()
    var tx = String(parsed.tx || "").trim()
    var validKinds = ["claim", "setup", "write", "add_token", "create", "cancel", "irrevocable", "signal", "transfer"]
    if (validKinds.indexOf(kind) < 0) return null
    if (phase === "finality") {
        if (tx === "") return null
    } else {
        if (reqId === "" || (kind !== "claim" && kind !== "setup" && kind !== "write" && kind !== "add_token")) return null
        phase = "request"
    }
    return {
        phase: phase,
        kind: kind,
        request: reqId,
        state: String(parsed.state || (tx !== "" ? "sent" : "pending")),
        tx: tx,
        at: String(parsed.at || ""),
        includedBlock: Number(parsed.includedBlock) || 0,
        confirmations: Number(parsed.confirmations) || 0,
        finalityDepth: Number(parsed.finalityDepth) > 0 ? Number(parsed.finalityDepth) : TX_FINALITY_DEPTH,
        startedAt: Number(parsed.startedAt) || 0,
        submittedAt: Number(parsed.submittedAt) || Number(parsed.startedAt) || 0,
        includedAt: Number(parsed.includedAt) || 0,
        lastAdvancedAt: Number(parsed.lastAdvancedAt) || Number(parsed.submittedAt) || Number(parsed.startedAt) || 0,
        isPrivate: !!parsed.isPrivate,
        detached: !!parsed.detached,
        nextWaiting: String(parsed.nextWaiting || ""),
        id: parsed.id !== undefined && parsed.id !== null ? String(parsed.id) : "",
        amount: String(parsed.amount || ""),
        amountDisplay: String(parsed.amountDisplay || ""),
        destAccount: String(parsed.destAccount || ""),
        feePayer: String(parsed.feePayer || ""),
        isToken: !!parsed.isToken,
        isAta: !!parsed.isAta,
        tokenName: String(parsed.tokenName || ""),
        to: String(parsed.to || ""),
        allClaimed: !!parsed.allClaimed,
        needsAtaSetup: !!parsed.needsAtaSetup,
        ataAccount: String(parsed.ataAccount || ""),
        tokenBase58: String(parsed.tokenBase58 || ""),
        actionKind: String(parsed.actionKind || ""),
        what: String(parsed.what || ""),
        targetAt: String(parsed.targetAt || ""),
        targetFor: parsed.targetFor !== undefined && parsed.targetFor !== null ? String(parsed.targetFor) : "",
        scheduleAddress: String(parsed.scheduleAddress || ""),
        source: String(parsed.source || ""),
        definition: String(parsed.definition || ""),
        label: String(parsed.label || ""),
        account: String(parsed.account || ""),
        snapshot: parsed.snapshot && typeof parsed.snapshot === "object" ? parsed.snapshot : null
    }
}

/// Rebuild a `pendingAction` finality watch object from a saved `phase: "finality"` record.
export function pendingActionFromSaved(saved) {
    if (!saved || saved.phase !== "finality" || !saved.tx) return null
    return {
        kind: saved.kind,
        isPrivate: !!saved.isPrivate,
        scheduleId: saved.id || saved.targetFor || "",
        scheduleAddress: saved.scheduleAddress || "",
        at: saved.at || saved.targetAt || (saved.kind === "claim" || saved.kind === "setup" ? "claim" : ""),
        tx: saved.tx,
        includedBlock: Number(saved.includedBlock) || 0,
        confirmations: Number(saved.confirmations) || 0,
        finalityDepth: Number(saved.finalityDepth) > 0 ? Number(saved.finalityDepth) : TX_FINALITY_DEPTH,
        startedAt: Number(saved.startedAt) || 0,
        submittedAt: Number(saved.submittedAt) || Number(saved.startedAt) || 0,
        includedAt: Number(saved.includedAt) || 0,
        lastAdvancedAt: Number(saved.lastAdvancedAt) || Number(saved.submittedAt) || Number(saved.startedAt) || 0,
        tries: 0,
        detached: !!saved.detached,
        nextWaiting: saved.nextWaiting || "Vest keeps checking until the transaction is final (6 blocks).",
        amount: saved.amount || "",
        amountDisplay: saved.amountDisplay || "",
        destAccount: saved.destAccount || "",
        feePayer: saved.feePayer || "",
        isToken: !!saved.isToken,
        isAta: !!saved.isAta,
        tokenName: saved.tokenName || "",
        to: saved.to || "",
        allClaimed: !!saved.allClaimed,
        needsAtaSetup: !!saved.needsAtaSetup,
        ataAccount: saved.ataAccount || "",
        tokenBase58: saved.tokenBase58 || "",
        actionKind: saved.actionKind || "",
        what: saved.what || "",
        targetAt: saved.targetAt || "",
        targetFor: saved.targetFor || "",
        source: saved.source || "",
        definition: saved.definition || "",
        label: saved.label || "",
        account: saved.account || "",
        snapshot: saved.snapshot || null
    }
}

/// Human label passed to `requestLine(req, what)` for a resumed Names Wallet request.
export function resumedNamesWhat(saved) {
    var s = saved || {}
    if (s.kind === "claim") return "the claim"
    if (s.kind === "setup") return "the holding set-up"
    if (s.kind === "add_token") {
        var lbl = clean(s.label || "").trim() || "token"
        return "setting up your " + lbl + " account"
    }
    if (s.kind === "write") return s.what || writeWhat(s.actionKind)
    return "the request"
}

/// Whether a Names Wallet `request_status` / `cancel_request` error indicates Names Wallet no
/// longer has that request id (e.g. Names Wallet itself restarted or pruned old requests).
export function isUnknownNamesRequestError(error) {
    return /unknown request|no such request|request not found|not found|does not exist/i.test(String(error == null ? "" : error))
}

/// Rebuild the `confirm` sheet object for a resumed public Names Wallet `"claim"` or `"setup"`
/// request so the claim sheet shows `"Waiting for you to approve the claim in Names Wallet."`
/// with `"Withdraw the request"` (or the sent-waiting line with `"Close"` once sent).
export function resumedNamesConfirm(saved, schedule) {
    var s = saved || {}
    var sc = schedule || null
    var sid = String(s.id || (sc && sc.id !== undefined ? sc.id : ""))
    if (s.kind === "setup") {
        var tok = clean(s.tokenName || (sc && (sc.tokenLabel || sc.token_name)) || "").trim() || "token"
        return {
            id: sid,
            resumed: true,
            isPrivate: false,
            isToken: true,
            needsHolding: true,
            needsAtaSetup: !!s.needsAtaSetup,
            tokenBase58: s.tokenBase58 || "",
            ataAccount: s.ataAccount || "",
            ataFallback: "",
            tokenName: tok,
            offer: {
                title: s.needsAtaSetup ? ("Set up your " + tok + " account") : ("Set up a " + tok + " holding"),
                line: "Waiting for your approval in Names Wallet.",
                tokenLine: s.tokenBase58 ? tokenFullLine(tok, s.tokenBase58) : tok,
                buttonLabel: ""
            },
            amountDisplay: s.amountDisplay || "",
            destAccount: s.destAccount || s.ataAccount || "",
            to: s.to || "",
            approveAs: "",
            feePayer: s.feePayer || (sc && sc.beneficiary) || "",
            feeText: "Names Wallet shows the exact fee before you approve.",
            fee: { ok: true, message: "", alarm: false }
        }
    }
    var tokName = clean(s.tokenName || (sc && (sc.tokenLabel || sc.token_name)) || "").trim()
    return {
        id: sid,
        resumed: true,
        isPrivate: false,
        isToken: !!s.isToken || (sc ? !isNative(sc.token) : false),
        isAta: !!s.isAta,
        tokenName: tokName,
        vestsOverTime: sc ? vestsOverTime(sc) : false,
        allClaimed: !!s.allClaimed || (sc ? claimTakesTheRest(sc) : false),
        snapshot: s.snapshot || scheduleSnapshot(sc),
        amount: s.amount || (sc && sc.claimable) || "",
        amountDisplay: s.amountDisplay || (sc && sc.claimable_display) || "",
        destAccount: s.destAccount || (sc && sc.beneficiary) || "",
        to: s.to || "",
        approveAs: "",
        feePayer: s.feePayer || (sc && sc.beneficiary) || "",
        feeText: "Names Wallet shows the exact fee before you approve.",
        fee: { ok: true, message: "", alarm: false }
    }
}

// ── Job T #1: Fast wallet-folder claim / set-up sheet with async dry-run fee ──────────────

export const ESTIMATING_FEE_LINE = "Estimating the fee…"

/// Initial wallet-folder public claim confirmation sheet as soon as fast chain reads know the
/// claimable amount and destination (before the dry run answers). Shows `"Estimating the fee…"`
/// with `checkingFee: true` and `fee.ok: false` so the Claim button stays disabled until the fee
/// check answers.
export function walletPublicConfirmBeforeFee(s, sum, opts) {
    var sched = s || {}
    var sm = sum || {}
    var o = opts || {}
    var isTok = !isNative(sched.token)
    var toArg = String(o.toArg || "")
    var tokDest = String(o.tokDest || "")
    var receiverToken = o.receiverToken || null
    var tokLabel = sm.token_name || sched.tokenLabel || ""
    var sumDest = sm.destination ? String(sm.destination).replace(/^Public\//, "") : ""
    var resolvedDest = sumDest !== ""
        ? sumDest
        : (tokDest !== ""
            ? (receiverToken && receiverToken.destAccount === tokDest && receiverToken.destHex ? receiverToken.destHex : tokDest)
            : sched.beneficiary)
    var destIsAta = sm.destination_is_ata === true
        || (sm.destination_is_ata === undefined && !!(receiverToken && receiverToken.isAta && base58Of(resolvedDest) === receiverToken.destAccount))
    var hasClaimable = above(sm.claimable || "0", "0")
    return {
        id: String(sched.id),
        walletSigner: true,
        isPrivate: false,
        isToken: isTok,
        isAta: destIsAta,
        tokenName: tokLabel,
        setupJustDone: o.setupJustDone || null,
        vestsOverTime: vestsOverTime(sched),
        allClaimed: claimTakesTheRest(sched),
        left: stillInSchedule(sched),
        snapshot: scheduleSnapshot(sched),
        amount: sm.claimable || "",
        amountDisplay: trimModuleDisplayAmount(sm.claimable_display || sched.claimable_display || "", sched.decimals),
        destAccount: resolvedDest,
        to: toArg,
        approveAs: "",
        feePayer: sched.beneficiary || "",
        checkingFee: hasClaimable,
        feeText: hasClaimable ? ESTIMATING_FEE_LINE : "None (nothing claimable)",
        fee: hasClaimable
            ? { ok: false, message: "", action: "" }
            : { ok: false, message: "Nothing is claimable right now.", action: "" }
    }
}

/// Apply the dry-run `pre_claim_summary` reply onto an open wallet-folder public claim sheet.
export function walletPublicConfirmAfterFee(prev, reply, decimals, fallbackBeneficiary) {
    if (!prev) return null
    if (!reply || !reply.ok || !reply.summary) {
        return Object.assign({}, prev, {
            checkingFee: false,
            feeText: "Couldn't check the fee",
            fee: {
                ok: false,
                message: mapAlreadyPendingError((reply && reply.error) || "Couldn't check the fee.", fallbackBeneficiary || prev.feePayer || ""),
                action: ""
            }
        })
    }
    var sum = reply.summary
    var parsed = walletPublicFee(sum, decimals, prev.left)
    return Object.assign({}, prev, {
        checkingFee: false,
        amount: sum.claimable || prev.amount || "",
        amountDisplay: trimModuleDisplayAmount(sum.claimable_display || prev.amountDisplay || "", sum.decimals),
        feeText: parsed.fee,
        fee: { ok: parsed.ok, message: parsed.status, action: parsed.action, alarm: parsed.alarm === true }
    })
}

/// Initial wallet-folder fixed token account (ATA) set-up sheet from fast chain reads
/// (`token_setup_plan` with `simulate: false`), before the dry run answers. Shows
/// `"Estimating the fee…"` and keeps the set-up button disabled until the fee check answers.
export function walletAtaSetupConfirmBeforeFee(s, plan, opts) {
    var sched = s || {}
    var r = plan || {}
    var o = opts || {}
    var tokB58 = String(o.tokB58 || r.definition || "")
    var ownerB58 = String(o.ownerB58 || r.owner || base58Of(sched.beneficiary || ""))
    var offer = ataSetupSheetOffer(r)
    return {
        id: String(sched.id),
        walletSigner: true,
        isPrivate: false,
        isToken: true,
        needsHolding: true,
        needsAtaSetup: true,
        plan: r,
        tokenBase58: r.definition || tokB58,
        tokenName: offer.label,
        ownerBase58: ownerB58,
        ataAccount: r.account || "",
        ataFallback: "",
        pendingAlreadyLine: "",
        offer: offer,
        snapshot: scheduleSnapshot(sched),
        amountDisplay: sched.claimable_display || "",
        destAccount: r.account || "",
        to: r.account ? ("Public/" + r.account) : "",
        approveAs: "",
        feePayer: r.fee_payer || sched.beneficiary || "",
        checkingFee: true,
        feeText: ESTIMATING_FEE_LINE,
        fee: { ok: false, message: "" }
    }
}

/// Apply the dry-run `token_setup_plan` (`simulate: true`) reply onto an open wallet-folder ATA
/// set-up sheet.
export function walletAtaSetupConfirmAfterFee(prev, reply, fallbackOwner) {
    if (!prev) return null
    if (!reply || !reply.ok) {
        return Object.assign({}, prev, {
            checkingFee: false,
            feeText: "Couldn't check the fee",
            fee: {
                ok: false,
                message: mapAlreadyPendingError((reply && reply.error) || "Couldn't check the fee.", fallbackOwner || prev.ownerBase58 || "")
            }
        })
    }
    var offer = ataSetupSheetOffer(reply)
    return Object.assign({}, prev, {
        checkingFee: false,
        plan: reply,
        offer: offer,
        feePayer: reply.fee_payer || prev.feePayer || "",
        feeText: offer.feeLine,
        fee: { ok: offer.canProceed, message: offer.shortfallLine }
    })
}

/// Initial wallet-folder private claim sheet from fast chain reads (`simulate: false`), before
/// the dry run answers. Shows `"Estimating the fee…"` with Claim privately disabled until done.
export function walletPrivateConfirmBeforeFee(s, sum, privateAccount) {
    var sched = s || {}
    var sm = sum || {}
    var hasClaimable = above(sm.claimable || "0", "0")
    return {
        id: String(sched.id),
        walletSigner: true,
        isPrivate: true,
        isToken: sm.is_token === true || !isNative(sched.token),
        vestsOverTime: vestsOverTime(sched),
        allClaimed: claimTakesTheRest(sched),
        left: stillInSchedule(sched),
        snapshot: scheduleSnapshot(sched),
        amount: sm.claimable || "",
        amountDisplay: trimModuleDisplayAmount(sm.claimable_display || sched.claimable_display || "", sched.decimals),
        destAccount: sm.destination || String(privateAccount || ""),
        signer: "Public/" + base58Of(sched.beneficiary || ""),
        signerHex: sched.beneficiary || "",
        disclosure: String(sm.disclosure || ""),
        checkingFee: hasClaimable,
        checkStartedAt: hasClaimable ? Date.now() : 0,
        needsProver: false,
        quoteChecked: !hasClaimable,
        checkResult: null,
        feeText: hasClaimable ? ESTIMATING_FEE_LINE : "None (nothing claimable)",
        fee: hasClaimable
            ? { ok: false, message: "", action: "" }
            : { ok: false, message: "Nothing is claimable right now.", action: "" }
    }
}

/// Apply the dry-run `pre_claim_summary` reply onto an open wallet-folder private claim sheet.
export function walletPrivateConfirmAfterFee(prev, reply, decimals, names, fallbackBeneficiary) {
    if (!prev) return null
    if (!reply || !reply.ok || !reply.summary) {
        return Object.assign({}, prev, {
            checkingFee: false,
            quoteChecked: true,
            checkResult: null,
            feeText: "Couldn't check the fee",
            fee: {
                ok: false,
                message: mapAlreadyPendingError((reply && reply.error) || "Couldn't check the fee.", fallbackBeneficiary || prev.signerHex || ""),
                action: ""
            }
        })
    }
    var sum = reply.summary
    var checked = walletPrivateCheck(sum, decimals, names, prev.left)
    return Object.assign({}, prev, {
        checkingFee: false,
        quoteChecked: true,
        checkResult: checked.check,
        amount: sum.claimable || prev.amount || "",
        amountDisplay: trimModuleDisplayAmount(sum.claimable_display || prev.amountDisplay || "", sum.decimals),
        disclosure: checked.disclosure || prev.disclosure || "",
        feeText: checked.parsed.fee,
        fee: { ok: checked.parsed.ok, message: checked.parsed.status, action: checked.parsed.action, alarm: checked.parsed.alarm === true }
    })
}

/// Whether the Claim / Claim privately button on the confirm sheet is enabled:
/// stays disabled while `checkingFee` is true or `!fee.ok`, and while a wallet send/proof runs.
export function confirmClaimButtonEnabled(confirm, walletSendJob, walletPrivateJob, claimRequest) {
    if (!confirm || confirm.checkingFee === true) return false
    if (!confirm.fee || confirm.fee.ok !== true) return false
    if (confirm.walletSigner) {
        return walletPrivateJob === null && walletSendJob === null
    }
    return !confirm.isPrivate || (claimRequest !== null && claimRequest.state === "pending")
}

/// Whether the Set up holding / fixed account button on the confirm sheet is enabled:
/// stays disabled while `checkingFee` is true, when an ATA fee check failed, or while sending.
export function setupHoldingButtonEnabled(confirm, walletSendJob) {
    if (!confirm || !confirm.needsHolding || confirm.checkingFee === true) return false
    if (confirm.needsAtaSetup && (!confirm.fee || confirm.fee.ok !== true)) return false
    return walletSendJob === null
}

// ── Job T #2: Stopping wallet folder while Names Wallet stays connected ───────────────────

/// Decide the immediate schedule list and mode after `"Stop using this folder"` (`close_wallet`):
/// - When Names Wallet is still connected (`namesConnected === true`), filter the cached chain
///   pool directly to `namesAccounts` so the view goes straight to Names Wallet's rows and never
///   flashes the full read-only list under `"Acting for …"`.
/// - Otherwise (no remaining signer), return the full read-only schedule list and reload via
///   `readChain(true)`.
export function schedulesAfterCloseWallet(allScannedSchedules, cachedSchedules, namesConnected, namesAccounts) {
    var roRows = readOnlySchedulesFromCache(allScannedSchedules, cachedSchedules)
    if (namesConnected === true) {
        var accts = toList(namesAccounts)
        if (accts.length > 0) {
            var pool = roRows.length > 0 ? roRows : toList(allScannedSchedules)
            var namesRows = schedulesForWalletSwitch(pool, accts, [])
            return {
                mode: "names",
                rows: namesRows,
                pool: roRows,
                accountsLoaded: true,
                readChainNow: false
            }
        }
        return {
            mode: "names",
            rows: [],
            pool: roRows,
            accountsLoaded: false,
            readChainNow: false
        }
    }
    return {
        mode: "readonly",
        rows: roRows,
        pool: roRows,
        accountsLoaded: false,
        readChainNow: true
    }
}

// ── Job T #3: Settings signer panel shows Names Wallet when Names is connected ────────────

/// Whether the Settings → Signing card shows the Names Wallet panel (with `"Disconnect Names
/// Wallet"`) or the LEZ wallet folder panel.
export function settingsSignerPanelState(walletFolderMode, settingsWalletExpanded, namesState) {
    var walletShown = !!walletFolderMode || !!settingsWalletExpanded
    var namesShown = !walletShown
    return {
        namesChosen: namesShown,
        walletChosen: walletShown,
        showNamesPanel: namesShown,
        showWalletPanel: walletShown,
        showDisconnectNames: namesShown && String(namesState || "") === "connected"
    }
}

// ── Job T #7: Fast Names Wallet install detection & distinct error states ─────────────────

export const NAMES_NOT_INSTALLED_LINE = "Names Wallet isn't installed in this Basecamp. Install it from the package manager, or use a LEZ wallet folder."
export const NAMES_SLOW_LINE = "Names Wallet is installed, but isn't answering yet (it may still be starting). Try again in a moment."
export const NAMES_PKG_TIMEOUT_MS = 3000
export const NAMES_PROBE_TIMEOUT_MS = 4500
export const NAMES_SLOW_TIMEOUT_MS = 20000

/// Parse Basecamp's `package_manager.getInstalledPackages` reply into `{known, packages, wallets, hasWallet}`.
/// Returns `known: true` when a valid non-empty installed-package list was returned so the SDK can
/// decide immediately with zero IPC calls to `names`.
export function parseInstalledPackages(raw) {
    var parsed = raw
    for (var depth = 0; depth < 2 && typeof parsed === "string"; depth++) {
        try { parsed = JSON.parse(parsed) } catch (error) { break }
    }
    var list = null
    if (Array.isArray(parsed)) {
        list = parsed
    } else if (parsed && typeof parsed === "object") {
        if (parsed.success === false) return { known: false, packages: null, wallets: [], hasWallet: false }
        if (Array.isArray(parsed.packages)) list = parsed.packages
        else if (Array.isArray(parsed.installed)) list = parsed.installed
        else if (Array.isArray(parsed.value)) list = parsed.value
    }
    if (!Array.isArray(list) || list.length === 0) {
        return { known: false, packages: null, wallets: [], hasWallet: false }
    }
    var wallets = SDK.walletRows(list)
    return {
        known: true,
        packages: list,
        wallets: wallets,
        hasWallet: wallets.length > 0
    }
}

/// Classify a Names Wallet connection failure into `"not_installed"`, `"slow"`, or `"other"`,
/// ensuring `"not_installed"` never offers `"Open Names Wallet"` and uses a distinct message from
/// `"installed but slow to answer"`.
export function classifyNamesConnectFailure(failure, namesInstallState, namesState) {
    var f = (failure && typeof failure === "object") ? failure : { error: String(failure == null ? "" : failure) }
    var install = String(namesInstallState || "unknown")
    var st = String(namesState || "")
    var errText = String(f.error == null ? "" : f.error)
    if (install === "not_installed" || st === "none" || f.none === true) {
        return {
            kind: "not_installed",
            text: NAMES_NOT_INSTALLED_LINE,
            showOpenNames: false,
            showUseWalletFolder: true,
            showCheckAgain: false
        }
    }
    var cp = connectProblem(errText)
    if (install === "installed") {
        if (cp.noWallet) {
            return {
                kind: "other",
                text: cp.text,
                showOpenNames: true,
                showUseWalletFolder: false,
                showCheckAgain: true
            }
        }
        if (f.timedOut === true || f.missing === true || f.unclear === true || f.busy === true
                || /not answering|no answer|restarting|not reachable|busy|timed out/i.test(errText)) {
            return {
                kind: "slow",
                text: NAMES_SLOW_LINE,
                showOpenNames: true,
                showUseWalletFolder: false,
                showCheckAgain: true
            }
        }
        return {
            kind: "other",
            text: cp.text || NAMES_SLOW_LINE,
            showOpenNames: true,
            showUseWalletFolder: false,
            showCheckAgain: true
        }
    }
    // Installation state unknown: an unanswered/unreachable probe means Names Wallet is not installed.
    if (st === "missing" || f.missing === true || f.unclear === true || f.timedOut === true
            || /not installed|not reachable|not found|not loaded|no answer|not answering|restarting|no such|unknown (module|method)/i.test(errText)) {
        return {
            kind: "not_installed",
            text: NAMES_NOT_INSTALLED_LINE,
            showOpenNames: false,
            showUseWalletFolder: true,
            showCheckAgain: false
        }
    }
    return {
        kind: "other",
        text: cp.text || NAMES_NOT_INSTALLED_LINE,
        showOpenNames: false,
        showUseWalletFolder: true,
        showCheckAgain: true
    }
}

/// Whether `"Open Names Wallet"` may be shown beside a connection error: ONLY when Names Wallet is
/// confirmed installed (never when missing/not installed, so Basecamp's raw load error is never hit).
export function showOpenNamesOnConnectError(connectErrorKind, namesInstallState, namesState) {
    if (String(connectErrorKind || "") === "not_installed") return false
    var st = String(namesState || "")
    if (st === "none" || st === "missing") return false
    return String(namesInstallState || "") === "installed"
}

// ── Job T #9: Scroll schedule detail card into view after clicking a row ──────────────────

/// Target `contentY` to bring the schedule detail card (`top..bottom`) into view after clicking a
/// row in a long schedule list (e.g. 211 rows, ~11,000 px above the detail card). Returns `null`
/// if the detail card's heading and body are already visible in the viewport; otherwise scrolls so
/// the top of the detail card sits cleanly near the top of the viewport (24 px margin).
export function scrollDetailTargetY(top, bottom, contentY, viewHeight, contentHeight) {
    var t = Number(top) || 0
    var b = Number(bottom) || 0
    var y = Number(contentY) || 0
    var vh = Number(viewHeight) || 0
    var ch = Number(contentHeight) || 0
    if (vh <= 0) return null
    var maxY = Math.max(0, ch - vh)
    if (t >= y && b <= y + vh) return null
    return Math.max(0, Math.min(t - 24, maxY))
}

// ── Job T #11: "Stop using this folder" only when a folder is actually open ──────────────

/// Whether `"Stop using this folder"` may be shown: ONLY when a LEZ wallet folder is actually open
/// (never after a failed wallet-folder open).
export function showStopFolderControl(walletFolderOpen) {
    return walletFolderOpen === true
}

// ── Job T #12: Read-only top line and Unvested tab subtitle without a signer ─────────────

export const READ_ONLY_TOP_LINE = "Read-only view: connect a signer to claim or create."
export const READ_ONLY_CLAIMABLE_NOTE = "Connect Names Wallet to see the ones paying you."

/// Heading for the Claimable section: personal only with a signer; neutral in read-only mode.
export function claimableHeading(hasSigner) {
    return hasSigner ? "Ready to claim" : "Schedules on the network"
}

/// Heading for the empty Claimable card: personal only with a signer; neutral in read-only mode.
export function claimableEmptyHeading(hasSigner) {
    return hasSigner ? "Nothing to claim right now" : "No unlocked schedules on the network"
}

/// Short line near the top of the screen when no signer is connected (`""` once connected).
export function readOnlyTopLine(hasSigner) {
    return hasSigner ? "" : READ_ONLY_TOP_LINE
}

/// Subtitle of the Still unvested card: personal wording only when a signer is connected;
/// neutral chain-wide wording in read-only mode.
export function unvestedSubtitle(hasSigner) {
    return hasSigner
        ? "These pay you later: nothing to claim yet."
        : "Schedules on the chain that have not fully unlocked yet."
}

// ── Job V #16: Inline Names Wallet connection status under SignerNeeded buttons ──────────

export const CHECKING_NAMES_LABEL = "Checking Names Wallet…"

/// Button busy state and inline status line shown directly under a SignerNeeded block's buttons
/// so every press of "Connect Names Wallet" gives visible feedback right where it was pressed.
export function signerConnectStatus(opts) {
    var o = opts || {}
    var connecting = !!o.connecting
    var namesState = String(o.namesState || "")
    var connectError = String(o.connectError || "").trim()
    var connectErrorKind = String(o.connectErrorKind || "")
    var namesInstallState = String(o.namesInstallState || "unknown")
    var working = connecting || namesState === "asking"
    var busyLabel = connecting
        ? CHECKING_NAMES_LABEL
        : (namesState === "asking" ? "Waiting for you in Names…" : CHECKING_NAMES_LABEL)
    var line = ""
    var alarm = false
    if (connecting) {
        line = CHECKING_NAMES_LABEL
    } else if (namesState === "asking") {
        line = "Names Wallet is open with the request: tick the accounts you use for Vest and approve. You come back here after."
    } else if (connectError !== "") {
        line = connectError
        alarm = true
    }
    var showOpenNames = connectError !== "" && !working
        && showOpenNamesOnConnectError(connectErrorKind, namesInstallState, namesState)
    var showCheckAgain = (namesState === "asking")
        || (connectError !== "" && !working && connectErrorKind !== "not_installed")
    return {
        working: working,
        busyLabel: busyLabel,
        line: line,
        alarm: alarm,
        showOpenNames: showOpenNames,
        showCheckAgain: showCheckAgain
    }
}

// ── Job V #19: Open-detail scroll anchoring & stable deterministic list order ────────────

/// Whether a vertical layout shift of the open schedule detail card should adjust `page.contentY`
/// so rows arriving above it during a scan keep the open detail stationary on screen.
/// - Always true while an action sheet (confirm, transfer, add-token) is open on the card.
/// - True whenever the card overlapped the visible viewport before the shift.
/// - False when the card was completely off-screen (e.g. user clicked "Back to list" to browse top).
export function shouldAnchorDetailScroll(prevTop, prevBottom, contentY, viewHeight, sheetActive) {
    if (sheetActive === true) return true
    var vh = Number(viewHeight) || 0
    if (vh <= 0) return false
    var top = Number(prevTop) || 0
    var bottom = Number(prevBottom)
    if (!isFinite(bottom) || bottom < top) bottom = top
    var y = Number(contentY) || 0
    return bottom > y && top < (y + vh)
}

function scheduleCategoryRank(s, pending) {
    var cat = receiveCategory(s, pending)
    if (cat === "claimable") return 0
    if (cat === "unvested") return 1
    return 2
}

function scheduleNumericKey(s) {
    if (!s) return null
    var raw = scheduleNumber(s)
    if (typeof raw === "number") return isFinite(raw) && raw >= 0 ? raw : null
    var text = String(raw == null ? "" : raw).trim()
    if (/^\d+$/.test(text)) return Number(text)
    return null
}

function scheduleCodeKey(s) {
    if (!s) return ""
    var b58 = String(s.address_base58 || "").trim()
    if (b58 !== "") return b58
    var addr = String(s.address || "").trim()
    if (addr !== "") return base58Of(addr) || addr
    return s.id !== undefined && s.id !== null ? String(s.id).trim() : ""
}

/// Fixed deterministic schedule comparator across restarts:
/// 1. Category: claimable first, then unvested, then closed.
/// 2. Schedule number ascending when known (numbered rows before unnumbered).
/// 3. Schedule code (`address_base58`, else canonical base58 of `address`, else `id`) ascending.
export function compareSchedulesStable(a, b, pending) {
    var rankDiff = scheduleCategoryRank(a, pending) - scheduleCategoryRank(b, pending)
    if (rankDiff !== 0) return rankDiff
    var numA = scheduleNumericKey(a)
    var numB = scheduleNumericKey(b)
    if (numA !== null && numB !== null && numA !== numB) return numA - numB
    if (numA !== null && numB === null) return -1
    if (numA === null && numB !== null) return 1
    var codeA = scheduleCodeKey(a)
    var codeB = scheduleCodeKey(b)
    if (codeA < codeB) return -1
    if (codeA > codeB) return 1
    var idA = a && a.id !== undefined && a.id !== null ? String(a.id) : ""
    var idB = b && b.id !== undefined && b.id !== null ? String(b.id) : ""
    if (idA < idB) return -1
    if (idA > idB) return 1
    return 0
}

/// Return a stably sorted copy of `schedules` using `compareSchedulesStable`.
export function sortSchedulesStable(schedules, pending) {
    var arr = toList(schedules).filter(function(s) { return !!s }).slice()
    arr.sort(function(a, b) { return compareSchedulesStable(a, b, pending) })
    return arr
}

// ── Items A–C: Stop waiting after 3 min, refusal feedback where pressed, detached guard ──

/// Whether `"Stop waiting here"` should be shown next to a waiting sent transaction:
/// true once a transaction hash exists, is not already detached, and EITHER:
/// - not yet included in a block and at least `STOP_WAITING_AFTER_MS` (3 minutes) have passed
///   since submission, OR
/// - included but not final yet and at least `STOP_WAITING_AFTER_MS` (3 minutes) have passed since
///   inclusion/submission OR since the confirmation count last advanced (so a slow block or stalled
///   finality poll never locks the app with no way out).
export function canStopWaiting(state, nowMs) {
    if (!state || state.detached === true) return false
    var tx = clean(String(state.txHash || state.tx || "")).trim()
    if (tx === "") return false
    var now = Number(nowMs) || 0
    if (now <= 0) return false
    var sinceSubmit = Number(state.submittedAt) || Number(state.startedAt) || 0
    if ((Number(state.includedBlock) || 0) > 0) {
        var sinceIncluded = Number(state.includedAt) || sinceSubmit
        var sinceAdvanced = Number(state.lastAdvancedAt) || sinceIncluded
        if (sinceIncluded > 0 && (now - sinceIncluded) >= STOP_WAITING_AFTER_MS) return true
        if (sinceAdvanced > 0 && (now - sinceAdvanced) >= STOP_WAITING_AFTER_MS) return true
        return false
    }
    if (sinceSubmit <= 0) return false
    return (now - sinceSubmit) >= STOP_WAITING_AFTER_MS
}

/// Whether a persisted `pending_names_request` value is a sent-or-included finality record that
/// must be restored and polled right away — independent of whether Names Wallet is connected.
export function parseResumablePendingFinality(rawSaved, currentPendingAction, detachedNamesActions) {
    var saved = parsePendingNamesRequest(rawSaved)
    if (!saved || saved.phase !== "finality" || !saved.tx) return null
    var tx = String(saved.tx).trim()
    if (currentPendingAction && String(currentPendingAction.tx || "").trim() === tx) return null
    var det = toList(detachedNamesActions)
    for (var i = 0; i < det.length; i++) {
        if (det[i] && String(det[i].tx || "").trim() === tx) return null
    }
    return pendingActionFromSaved(saved)
}

/// Whether `pollPendingAction` should issue a poll now:
/// - Any record with a submitted `tx` hash needs ONLY `chainOpen` (never Names Wallet or any
///   signer — reading the chain needs no signer!).
/// - Legacy records without a `tx` hash still require `chainOpen && hasSigner`.
export function shouldPollPendingAction(pa, chainOpen, pollInFlight, hasSigner) {
    if (!pa || !chainOpen || pollInFlight) return false
    if (pa.tx && String(pa.tx).trim() !== "") return true
    return !!hasSigner
}

/// Apply one `wallet_send_status("tx:<hash>")` poll reply to a `pendingAction`, returning
/// `{ action, next, outcome, statusLine, needsListRefresh, keepPolling }`.
/// - On `"final"` / `"reverted"`: `next` is `null` (unlocked) and `keepPolling` is `false`.
/// - On `"included"`: advances `includedBlock`/`confirmations`, updates `includedAt`/`lastAdvancedAt`
///   when state changed, and keeps polling.
/// - On `"pending"` with `reorged`: resets `includedBlock`/`confirmations` to 0 so the UI returns
///   to `"Sent · waiting…"` and keeps polling.
/// - On `"unknown"` (transient error): keeps current `includedBlock`/`confirmations`, increments
///   `tries`, and keeps polling (without touching `lastAdvancedAt` so 3-min Stop waiting still trips).
export function applyPendingTxPoll(pa, reply, nowMs, scanTip) {
    var cur = pa || {}
    var now = Number(nowMs) || 0
    var outcome = namesPendingTxOutcome(cur, reply)
    var tries = (Number(cur.tries) || 0) + 1
    var prevBlock = Number(cur.includedBlock) || 0
    if (outcome.action === "final" || outcome.action === "reverted") {
        return {
            action: outcome.action,
            next: null,
            outcome: outcome,
            statusLine: "",
            needsListRefresh: true,
            keepPolling: false
        }
    }
    if (outcome.action === "included") {
        var nextIncludedAt = prevBlock > 0 && prevBlock === outcome.block
            ? (Number(cur.includedAt) || now || Number(cur.submittedAt) || Number(cur.startedAt) || 0)
            : (now || Number(cur.includedAt) || Number(cur.submittedAt) || Number(cur.startedAt) || 0)
        var nextAdvancedAt = outcome.changed
            ? (now || Number(cur.lastAdvancedAt) || nextIncludedAt)
            : (Number(cur.lastAdvancedAt) || nextIncludedAt)
        var nextInc = Object.assign({}, cur, {
            tries: tries,
            includedBlock: outcome.block,
            confirmations: outcome.confirmations,
            finalityDepth: outcome.finalityDepth,
            includedAt: nextIncludedAt,
            lastAdvancedAt: nextAdvancedAt
        })
        return {
            action: "included",
            next: nextInc,
            outcome: outcome,
            statusLine: namesPendingStatusLine(nextInc, scanTip),
            needsListRefresh: outcome.block !== prevBlock,
            keepPolling: true
        }
    }
    if (outcome.action === "pending") {
        var nextPend = outcome.reorged
            ? Object.assign({}, cur, {
                tries: tries,
                includedBlock: 0,
                confirmations: 0,
                includedAt: 0,
                finalityDepth: outcome.finalityDepth
            })
            : Object.assign({}, cur, { tries: tries })
        return {
            action: "pending",
            next: nextPend,
            outcome: outcome,
            statusLine: namesPendingStatusLine(nextPend, scanTip),
            needsListRefresh: outcome.reorged,
            keepPolling: true
        }
    }
    var nextUnk = Object.assign({}, cur, { tries: tries })
    return {
        action: "unknown",
        next: nextUnk,
        outcome: outcome,
        statusLine: namesPendingStatusLine(nextUnk, scanTip),
        needsListRefresh: false,
        keepPolling: true
    }
}

/// Plain refusal sentence shown right where an action was pressed while a send or proof is
/// blocking new actions (`""` when nothing is blocking).
export function pendingSendRefusal(state) {
    var s = state || {}
    if (s.walletPrivateJob && s.walletPrivateJob.job) {
        var ptx = clean(String(s.walletPrivateJob.txHash || "")).trim()
        if (ptx === "") return "A private claim is still proving. Wait for it to finish before starting another action."
        return PENDING_SEND_REFUSAL_LINE
    }
    if (s.walletSendJob && (s.walletSendJob.job || s.walletSendJob.pendingStart)) {
        return PENDING_SEND_REFUSAL_LINE
    }
    if (s.pendingAction && s.pendingAction.tx) {
        return PENDING_SEND_REFUSAL_LINE
    }
    if (s.claimRequest || s.writeRequest) {
        // Vest 0.11.5: a request Names Wallet has already sent is no longer open there (nothing to
        // finish or withdraw); its transaction is on its way, so the plain sending line says why.
        var open = [s.claimRequest, s.writeRequest].some(function(r) { return !!r && requestTx(r) === "" && !isSentWaiting(r) })
        return open ? OPEN_REQUEST_REFUSAL_LINE : PENDING_SEND_REFUSAL_LINE
    }
    return ""
}

/// Whether starting `kind` on `(scheduleId, scheduleAddress)` is still blocked by a detached
/// ("Stop waiting here") transaction that hasn't landed yet (never allow a double send of
/// the same action on the same schedule).
export function isActionBlockedByDetached(detachedList, kind, scheduleId, scheduleAddress) {
    var list = toList(detachedList)
    var k = String(kind || "").trim()
    var sid = String(scheduleId == null ? "" : scheduleId).trim()
    var addr = normalizeAccountKey(scheduleAddress || "")
    for (var i = 0; i < list.length; i++) {
        var item = list[i]
        if (!item) continue
        var ik = String(item.kind || "").trim()
        var sameKind = ik === k || ((ik === "claim" || ik === "claim_private") && (k === "claim" || k === "claim_private"))
        if (!sameKind) continue
        var itemSid = String(item.scheduleId !== undefined && item.scheduleId !== null ? item.scheduleId : (item.schedule_id !== undefined && item.schedule_id !== null ? item.schedule_id : "")).trim()
        var itemAddr = normalizeAccountKey(item.scheduleAddress || item.schedule_address || "")
        if ((sid !== "" && itemSid !== "" && sid === itemSid) || (addr !== "" && itemAddr !== "" && addr === itemAddr)) {
            return true
        }
        if (k === "create" && ik === "create" && sid === "" && addr === "") return true
    }
    return false
}
