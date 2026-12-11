// Pure logic for the vesting viewer: borsh decoding of on-chain state/events, the vesting maths
// (BigInt, floor, identical to vesting-core), next unlock, and input classification.
// No DOM, no chain calls. Node-testable against recorded fixtures.
// SPDX-License-Identifier: MIT OR Apache-2.0

import { Reader, base58Decode, base58Encode, fromHex, pad32, sha256, toHex, utf8 } from './logos-sdk/util.js';
import { isValidName, normalizeName } from './logos-sdk/lns.js';

const SEED_TAG = utf8.encode('/RFP017/vesting/schedule/v1');
const CONFIG_SEED_TAG = utf8.encode('/RFP017/vesting/config/v1');
const PDA_PREFIX = pad32('/LEE/v0.2/AccountId/PDA/');
const MAX_TRANCHES = 64;
export const CONFIG_STATE_TAG = 0xC0;
export const CONFIG_VERSION = 1;
export const NON_CANONICAL_TOKEN_MSG = "Vest only accepts tokens made with the network's token program.";

/** C = PDA(V, SHA256(CONFIG_SEED_TAG)) — program/src/lib.rs config_address. */
export async function configAddress(program) {
  const programBytes = base58Decode(program);
  if (!programBytes || programBytes.length !== 32) throw new Error('bad program id');
  const seed = await sha256(CONFIG_SEED_TAG);
  return base58Encode(await sha256(PDA_PREFIX, programBytes, seed));
}

/** S = PDA(V, SHA256(SEED_TAG | creator | nonce)) — program/src/lib.rs schedule_address. */
export async function scheduleAddress(program, creator, nonce) {
  const programBytes = base58Decode(program);
  const creatorBytes = base58Decode(creator);
  if (!programBytes || programBytes.length !== 32) throw new Error('bad program id');
  if (!creatorBytes || creatorBytes.length !== 32) throw new Error('bad creator account');
  const nonceBytes = typeof nonce === 'string' ? utf8.encode(nonce).subarray(0, 32) : nonce;
  const nonce32 = new Uint8Array(32);
  nonce32.set(nonceBytes.subarray(0, 32));
  const seed = await sha256(SEED_TAG, creatorBytes, nonce32);
  return base58Encode(await sha256(PDA_PREFIX, programBytes, seed));
}

// ── borsh decoding (program/src/lib.rs + core/src/types.rs) ──────────────────────────

function decodeAsset(reader) {
  const tag = reader.u8();
  if (tag === 0) return { kind: 'native' };
  if (tag === 1) return { kind: 'token', program: reader.id(), definition: reader.hex32() };
  throw new Error(`unknown asset tag ${tag}`);
}

function decodeKind(reader) {
  const tag = reader.u8();
  if (tag === 0) return { kind: 'cliff-linear', start: reader.u64(), cliff: reader.u64(), end: reader.u64() };
  if (tag === 1) return { kind: 'linear', start: reader.u64(), end: reader.u64() };
  if (tag === 2) return { kind: 'milestone', tranches: reader.vec(() => reader.u128(), MAX_TRANCHES) };
  throw new Error(`unknown schedule kind ${tag}`);
}

function decodeSchedule(reader) {
  return {
    creator: reader.id(),
    beneficiary: reader.id(),
    token: reader.hex32(),
    total: reader.u128(),
    claimed: reader.u128(),
    ...decodeKind(reader),
    cancelable: reader.bool(),
    transferable: reader.bool(),
    cancelAuthority: reader.id(),
    milestoneAuthority: reader.id(),
    signalled: reader.vec(() => BigInt(reader.u64()), 4),
    cancelled: reader.option(() => ({ at: BigInt(reader.u64()), vestedAtCancel: reader.u128() })),
    lastTime: BigInt(reader.u64()),
    version: reader.u8(),
  };
}

function skipNewSchedule(reader) {
  reader.take(32); // nonce
  reader.take(32); // beneficiary
  decodeAsset(reader);
  reader.u128(); // total
  decodeKind(reader);
  reader.option(() => reader.bool()); // cancelable
  reader.option(() => reader.bool()); // transferable
  reader.option(() => reader.take(32)); // cancel authority
  reader.option(() => reader.take(32)); // milestone authority
  reader.option(() => { reader.u128(); reader.u128(); }); // sponsor
}

function skipOp(reader) {
  const tag = reader.u8();
  if (tag === 0) { reader.take(32); reader.bool(); return; } // Claim
  if (tag === 1 || tag === 2) return; // Cancel / MakeIrrevocable
  if (tag === 3) { reader.u32(); return; } // SignalMilestone
  if (tag === 4) { reader.take(32); return; } // TransferBeneficiary
  throw new Error(`unknown op tag ${tag}`);
}

function skipPending(reader) {
  const tag = reader.u8();
  if (tag === 0) { reader.take(32); skipNewSchedule(reader); return; } // Create
  if (tag === 1) { reader.take(32); skipOp(reader); return; } // Op
  throw new Error(`unknown pending tag ${tag}`);
}

/** Decode the whole state at (S, V): ScheduleState from program/src/lib.rs. */
export function decodeScheduleState(bytes) {
  const reader = new Reader(bytes instanceof Uint8Array ? bytes : Uint8Array.from(bytes));
  const version = reader.u8();
  const nonce = reader.hex32();
  const asset = decodeAsset(reader);
  const schedule = reader.option(() => decodeSchedule(reader));
  const float = reader.u128();
  const perClaim = reader.u128();
  const hasPending = reader.u8();
  if (hasPending > 1) throw new Error('bad pending tag');
  if (hasPending) skipPending(reader);
  reader.expectEnd();
  return { version, nonce, asset, schedule, float, perClaim };
}

/** Decode the write-once config state at (C, V): ConfigState from program/src/lib.rs. */
export function decodeConfigState(bytes) {
  const reader = new Reader(bytes instanceof Uint8Array ? bytes : Uint8Array.from(bytes));
  const tag = reader.u8();
  const version = reader.u8();
  const tokenProgram = reader.id();
  reader.expectEnd();
  if (tag !== CONFIG_STATE_TAG || version !== CONFIG_VERSION) {
    throw new Error(`unexpected config state (tag=${tag}, version=${version})`);
  }
  return { tag, version, tokenProgram };
}

/** Fail-closed check of a schedule's asset against (C, V) and optional network profile pin. */
export function checkScheduleAsset(asset, onChainConfig, profileTokenProgram = '') {
  if (!asset || asset.kind === 'native') {
    return { ok: true, reason: '', tokenProgram: '' };
  }
  if (!onChainConfig || !onChainConfig.tokenProgram) {
    return {
      ok: false,
      reason: `${NON_CANONICAL_TOKEN_MSG} This vesting program's token config is not initialized yet.`,
      tokenProgram: asset.program || '',
    };
  }
  const canonical = onChainConfig.tokenProgram;
  if (profileTokenProgram && profileTokenProgram !== canonical) {
    return {
      ok: false,
      reason: `${NON_CANONICAL_TOKEN_MSG} On-chain config (${canonical}) does not match the network profile (${profileTokenProgram}).`,
      tokenProgram: asset.program || '',
    };
  }
  if (asset.program !== canonical) {
    return {
      ok: false,
      reason: `${NON_CANONICAL_TOKEN_MSG} This schedule uses token program ${asset.program}, not ${canonical}.`,
      tokenProgram: asset.program || '',
    };
  }
  return { ok: true, reason: '', tokenProgram: canonical };
}

function decodeCoreEvent(reader) {
  const tag = reader.u8();
  if (tag === 0) {
    const value = {
      name: 'Schedule created', creator: reader.id(), beneficiary: reader.id(), token: reader.hex32(),
      total: reader.u128(), ...decodeKind(reader), cancelable: reader.bool(), transferable: reader.bool(),
      cancelAuthority: reader.id(), milestoneAuthority: reader.id(), at: reader.u64(),
    };
    return value;
  }
  if (tag === 1) return { name: 'Claimed', amount: reader.u128(), toPrivate: reader.bool(), claimedTotal: reader.u128(), at: reader.u64() };
  if (tag === 2) return { name: 'Cancelled', vestedAtCancel: reader.u128(), refund: reader.u128(), at: reader.u64() };
  if (tag === 3) {
    const index = Number(reader.u8()) | (Number(reader.u8()) << 8); // u16 LE
    return { name: 'Milestone unlocked', index, amount: reader.u128(), at: reader.u64() };
  }
  if (tag === 4) return { name: 'Person receiving changed', old: reader.id(), new: reader.id(), at: reader.u64() };
  if (tag === 5) return { name: 'Made permanent', at: reader.u64() };
  throw new Error(`unknown event tag ${tag}`);
}

/** A VestingEvent record from a LEZ event log: schedule account + core::Event. */
export function decodeVestingEvent(bytes) {
  const reader = new Reader(bytes instanceof Uint8Array ? bytes : Uint8Array.from(bytes));
  const schedule = reader.id();
  const event = decodeCoreEvent(reader);
  reader.expectEnd();
  return { schedule, event };
}

// ── vesting maths: exact BigInt floor, same as vesting-core ──────────────────────────

function linearVested(total, start, end, at) {
  if (at <= start) return 0n;
  if (at >= end) return total;
  return (total * (at - start)) / (end - start);
}

export function vestedAt(schedule, now) {
  if (!schedule) return 0n;
  if (schedule.cancelled) return schedule.cancelled.vestedAtCancel;
  const at = BigInt(now) > schedule.lastTime ? BigInt(now) : schedule.lastTime;
  if (schedule.kind === 'milestone') {
    let vested = 0n;
    schedule.tranches.forEach((amount, index) => {
      const word = Math.floor(index / 64), bit = BigInt(index % 64);
      if ((schedule.signalled[word] ?? 0n) & (1n << bit)) vested += amount;
    });
    return vested;
  }
  if (schedule.kind === 'cliff-linear' && at < BigInt(schedule.cliff)) return 0n;
  return linearVested(schedule.total, BigInt(schedule.start), BigInt(schedule.end), at);
}

export function claimableAt(schedule, now) {
  const vested = vestedAt(schedule, now);
  return vested > schedule.claimed ? vested - schedule.claimed : 0n;
}

export function lockedAt(schedule, now) {
  // A cancelled schedule locks nothing: what hadn't vested went back to the grantor.
  if (schedule && schedule.cancelled) return 0n;
  const vested = vestedAt(schedule, now);
  return vested < schedule.total ? schedule.total - vested : 0n;
}

/** Next unlock: { at: bigint|null, text } — null when nothing more will unlock. */
export function nextUnlock(schedule, now) {
  if (!schedule || schedule.cancelled) return { at: null, text: 'cancelled — nothing further unlocks' };
  if (schedule.kind === 'milestone') {
    for (let index = 0; index < schedule.tranches.length; index += 1) {
      const word = Math.floor(index / 64), bit = BigInt(index % 64);
      if (!((schedule.signalled[word] ?? BigInt(0)) & (BigInt(1) << bit))) {
        return { at: null, text: `milestone ${index + 1} is waiting to be unlocked` };
      }
    }
    return { at: null, text: 'all milestones unlocked' };
  }
  if (schedule.claimed >= schedule.total) return { at: null, text: 'fully claimed' };
  const nowBig = BigInt(now);
  const lastTime = schedule.lastTime ?? BigInt(0);
  const effective = nowBig > lastTime ? nowBig : lastTime;
  const endBig = BigInt(schedule.end);
  if (schedule.kind === 'cliff-linear' && effective < BigInt(schedule.cliff)) {
    return { at: BigInt(schedule.cliff), text: 'cliff' };
  }
  if (effective >= endBig) return { at: null, text: 'fully unlocked' };
  const current = claimableAt(schedule, effective);
  if (claimableAt(schedule, endBig) <= current) return { at: null, text: 'fully unlocked' };
  // claimableAt is monotone: binary search the first time claimable grows above `current` (as core does).
  let low = effective + BigInt(1), high = endBig;
  while (low < high) {
    const mid = low + (high - low) / BigInt(2);
    if (claimableAt(schedule, mid) > current) high = mid; else low = mid + BigInt(1);
  }
  return { at: low, text: 'unlocking evenly' };
}

// ── presentation ─────────────────────────────────────────────────────────────────────

export const NATIVE_TOKEN = '00'.repeat(32);
export const LEZ_DECIMALS = 0;

export function isNativeToken(token) {
  return token === undefined || token === null || token === '' || String(token).toLowerCase() === NATIVE_TOKEN;
}

export function grouped(value) {
  const text = String(value);
  return /^\d+$/.test(text) ? text.replace(/\B(?=(\d{3})+(?!\d))/g, ',') : text;
}

/** Base units as whole tokens of `decimals` places, grouped, trailing zeros dropped
 * ("1500000000000000000", 18 → "1.5"), as the Vest app and module show them. */
export function fromBase(value, decimals = 0) {
  const amount = typeof value === 'bigint' ? value : BigInt(value);
  const dec = Number.isInteger(decimals) && decimals >= 0 ? decimals : 0;
  if (dec === 0) return grouped(amount);
  const base = 10n ** BigInt(dec);
  const whole = amount / base;
  const frac = amount % base;
  if (frac === 0n) return grouped(whole);
  return `${grouped(whole)}.${frac.toString().padStart(dec, '0').replace(/0+$/, '')}`;
}

/**
 * Vest 0.10.3: the profile's `tokens` (`[{symbol, name, definitionId, decimals}]`, Logos's AMM
 * registry shape) as `[{symbol, decimals, definition}]`, `definition` 64 lowercase hex (how a
 * schedule names its token). Entries without a 32-byte definition, a symbol or whole decimals
 * 0..38 are left out.
 */
export function tokensOf(profile) {
  const out = [];
  for (const item of Array.isArray(profile?.tokens) ? profile.tokens : []) {
    const bytes = typeof item?.definitionId === 'string' ? base58Decode(item.definitionId.trim()) : null;
    const symbol = String(item?.symbol ?? '').trim();
    const decimals = item?.decimals;
    if (!bytes || bytes.length !== 32 || !symbol || symbol.toUpperCase() === 'LEZ') continue;
    if (!Number.isInteger(decimals) || decimals < 0 || decimals > 38) continue;
    out.push({ symbol, decimals, definition: toHex(bytes) });
  }
  return out;
}

/** An amount of `token`: native LEZ with the network's decimals; a token the profile lists in
 * whole tokens with its symbol ("100 TKNA"); any other token in base units. */
export function amountText(value, token = NATIVE_TOKEN, decimals = LEZ_DECIMALS, tokens = []) {
  const amount = typeof value === 'bigint' ? value : BigInt(value);
  if (!isNativeToken(token)) {
    const listed = (tokens || []).find((t) => t.definition === String(token).toLowerCase());
    return listed ? `${fromBase(amount, listed.decimals)} ${listed.symbol}` : `${grouped(amount)} base units`;
  }
  const dec = Number.isInteger(decimals) && decimals >= 0 ? decimals : LEZ_DECIMALS;
  return `${fromBase(amount, dec)} LEZ`;
}

export function describeSchedule(schedule, now, decimals = LEZ_DECIMALS, tokens = []) {
  if (!schedule) return null;
  const next = nextUnlock(schedule, now);
  const fmt = (value) => amountText(value, schedule.token, decimals, tokens);
  const stillClaimable = claimableAt(schedule, now);
  return {
    kind: schedule.kind,
    total: fmt(schedule.total),
    vested: fmt(vestedAt(schedule, now)),
    claimed: fmt(schedule.claimed),
    claimable: fmt(stillClaimable),
    locked: fmt(lockedAt(schedule, now)),
    nextUnlock: next.at === null ? next.text : `${next.text} at ${new Date(Number(next.at)).toISOString()}`,
    cancelled: schedule.cancelled ? `yes at ${new Date(Number(schedule.cancelled.at)).toISOString()} (${fmt(stillClaimable)} still claimable)` : 'no',
    transferable: schedule.transferable ? 'yes' : 'no',
    creator: schedule.creator,
    beneficiary: schedule.beneficiary,
    lastTime: new Date(Number(schedule.lastTime)).toISOString(),
  };
}

/** What the address box means: a 32-byte address (base58, optional `Public/`, or 64-char hex)
 * or an LNS v8 name (normalized via `lns.normalizeName`). */
export function classifyInput(text) {
  const trimmed = String(text ?? '').trim();
  if (!trimmed) throw new Error('Enter an address or an LNS name.');
  const bare = trimmed.replace(/^Public\//, '');
  if (/^(?:0x)?[0-9a-fA-F]{64}$/.test(bare)) {
    return { type: 'account', value: base58Encode(fromHex(bare)) };
  }
  if (bare.length >= 32 && bare.length <= 44 && base58Decode(bare)?.length === 32) {
    return { type: 'account', value: bare };
  }
  if (trimmed !== bare) {
    throw new Error('Enter an address or an LNS name.');
  }
  const normalized = normalizeName(trimmed);
  if (isValidName(normalized)) return { type: 'name', value: normalized };
  throw new Error('Enter an address or an LNS name.');
}

/** What the viewer calls an earlier Vest deployment without a label of its own. */
export const EARLIER_VEST = 'Earlier Vest';

/**
 * The Vest deployments to read, current first: `[{ program, tokenProgram, floor, earlier,
 * label }]`. The current one is `program` (the page's field) or the profile's
 * `programs.vesting`, on `programs.token`; the earlier ones are `programs.vesting_legacy`
 * (`{id, floor_block, token, label?}`), each on its own token program: their schedules are still
 * shown, and no new schedule is made there. A field naming an earlier deployment reads that one
 * alone. `sameNetwork` false (another node than the profile's): the field's program only, with
 * no pinned token program.
 */
export function deploymentsOf(profile, program = '', sameNetwork = true) {
  const entry = profile?.programs?.vesting;
  const profileProgram = String((entry && typeof entry === 'object' ? entry.id : entry) || '').trim();
  const current = String(program || profileProgram || '').trim();
  if (!sameNetwork) {
    return current ? [{ program: current, tokenProgram: '', floor: null, earlier: false, label: '' }] : [];
  }
  const legacy = (Array.isArray(profile?.programs?.vesting_legacy) ? profile.programs.vesting_legacy : [])
    .map((item) => ({
      program: String(item?.id || '').trim(),
      tokenProgram: String(item?.token || ''),
      floor: item?.floor_block ?? null,
      earlier: true,
      label: String(item?.label || EARLIER_VEST),
    }))
    .filter((d, i, all) => d.program && d.program !== profileProgram && all.findIndex((o) => o.program === d.program) === i);
  const chosenEarlier = legacy.find((d) => d.program === current);
  if (chosenEarlier) return [chosenEarlier];
  const out = [];
  if (current) {
    out.push({
      program: current,
      tokenProgram: String(profile?.programs?.token || ''),
      floor: current === profileProgram && entry && typeof entry === 'object' ? (entry.floor_block ?? null) : null,
      earlier: false,
      label: '',
    });
  }
  return out.concat(legacy);
}

/** The deployment line under a schedule: "Current Vest (<program>)" or its earlier label. */
export function deploymentLine(deployment) {
  if (!deployment) return '';
  return deployment.earlier
    ? `${deployment.label || EARLIER_VEST} (${deployment.program}): its schedules can still be claimed and cancelled; no new schedule is made there.`
    : `Current Vest (${deployment.program})`;
}
