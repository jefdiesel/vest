import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { base58Encode, fromBase64 } from '../logos-sdk/util.js';
import { forwardOf } from '../logos-sdk/lns.js';
import {
  amountText, checkScheduleAsset, claimableAt, classifyInput, configAddress, CONFIG_STATE_TAG,
  CONFIG_VERSION, decodeConfigState, decodeScheduleState, decodeVestingEvent, describeSchedule,
  deploymentLine, deploymentsOf, EARLIER_VEST, fromBase,
  grouped, lockedAt, nextUnlock, NON_CANONICAL_TOKEN_MSG, scheduleAddress, tokensOf, vestedAt,
} from '../logic.mjs';

const fixture = JSON.parse(readFileSync(new URL('./fixtures/state.json', import.meta.url), 'utf8'));
const state = (name) => decodeScheduleState(fromBase64(fixture[name]));

test('decodes ScheduleState and the inner core::Schedule', () => {
  const cliff = state('cliff');
  assert.equal(cliff.version, 1);
  assert.equal(cliff.asset.kind, 'native');
  assert.equal(cliff.schedule.kind, 'cliff-linear');
  assert.equal(cliff.schedule.total, 1000n);
  assert.equal(cliff.schedule.claimed, 100n);
  assert.equal(cliff.schedule.cliff, 400);
  assert.equal(cliff.schedule.end, 1000);
  assert.equal(cliff.float, 0n);
  assert.equal(cliff.perClaim, 0n);
  assert.equal(state('milestone').schedule.kind, 'milestone');
  assert.deepEqual(state('milestone').schedule.tranches, [400n, 600n]);
});

test('vested/claimable/locked use BigInt floor maths matching vesting-core', () => {
  const cliff = state('cliff').schedule;
  assert.equal(vestedAt(cliff, 200), 0n); // nothing before the cliff
  assert.equal(vestedAt(cliff, 400), 400n); // the cliff lump
  assert.equal(vestedAt(cliff, 700), 700n);
  assert.equal(vestedAt(cliff, 1000), 1000n);
  assert.equal(vestedAt(cliff, 5000), 1000n);
  assert.equal(claimableAt(cliff, 700), 600n);
  assert.equal(lockedAt(cliff, 700), 300n);
});

test('the high-water mark in state is respected', () => {
  const linear = state('linear').schedule;
  assert.equal(linear.lastTime, 500n);
  assert.equal(vestedAt(linear, 100), 500n);
  assert.equal(vestedAt(linear, 700), 700n);
});

test('milestone vesting sums only signalled tranches', () => {
  const milestone = state('milestone').schedule;
  assert.equal(vestedAt(milestone, 0), 400n);
  assert.equal(claimableAt(milestone, 0), 400n);
});

test('cancellation freezes vested tokens', () => {
  const cancelled = state('cancelled').schedule;
  assert.equal(cancelled.cancelled.vestedAtCancel, 500n);
  assert.equal(vestedAt(cancelled, 9999), 500n);
  assert.equal(claimableAt(cancelled, 9999), 250n); // 500 vested - 250 claimed
  assert.equal(lockedAt(cancelled, 9999), 0n); // the unvested rest went back to the grantor
});

test('next unlock text and time', () => {
  const cliff = state('cliff').schedule;
  assert.deepEqual(nextUnlock(cliff, 200), { at: 400n, text: 'cliff' });
  assert.equal(nextUnlock(cliff, 400).at, 401n);
  assert.match(nextUnlock(state('milestone').schedule, 0).text, /milestone 2/);
  assert.equal(nextUnlock(state('cancelled').schedule, 0).at, null);
  assert.equal(describeSchedule(cliff, 700).claimable, '600 LEZ');
  assert.match(describeSchedule(cliff, 700).cancelled, /^no$/);
});

test('decodes a VestingEvent', () => {
  const record = decodeVestingEvent(fromBase64(fixture.event));
  assert.equal(record.schedule, base58Encode(new Uint8Array(32).fill(9)));
  assert.deepEqual(record.event, {
    name: 'Claimed', amount: 200n, toPrivate: true, claimedTotal: 400n, at: 700,
  });
});

test('PDA derivation has a fixed vector', async () => {
  const creator = base58Encode(new Uint8Array(32).fill(1));
  const testProgram = '2kgxMAueD56gK2tArRA4ziFFw1Hz4W6njVZWGNJXHeM2';
  assert.equal(await scheduleAddress(testProgram, creator, 's'), 'DatwjdUNZmUVRzAUvNvUqZ4ar5apmER3GKDdc8B1QqDQ');
});

test('viewer network profile targets LEZ v0.4.1 testnet', () => {
  const profile = JSON.parse(readFileSync(new URL('../network.json', import.meta.url), 'utf8'));
  assert.equal(profile.lez_version, '0.4.1');
  assert.equal(profile.native_decimals, 0);
  assert.equal(profile.rpc, 'https://testnet.lez.logos.co');
  assert.equal(profile.channel_id, '0404040404040404040404040404040404040404040404040404040404040404');
  assert.equal(profile.zone_id, '52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb');
  assert.equal(profile.programs.registry, '7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U');
  // New schedules: Vest Ag79c on Logos's official token program FWX7CE (2026-12-10).
  assert.equal(profile.programs.vesting, 'Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE');
  assert.equal(profile.programs.token, 'FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y');
  // The first deployment stays readable, on its own token program.
  assert.deepEqual(profile.programs.vesting_legacy.map((d) => [d.id, d.floor_block, d.token]), [
    ['H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN', 2690, 'DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD'],
  ]);
});

test('input classification and amount formatting', () => {
  const b58 = base58Encode(new Uint8Array(32).fill(1));
  const hex = '01'.repeat(32);
  const zeroB58 = '1'.repeat(32); // 32 lowercase/digit chars that decode to 32 zero bytes
  assert.deepEqual(classifyInput('  jef05 '), { type: 'name', value: 'jef05' });
  assert.deepEqual(classifyInput('Alice.LEZ'), { type: 'name', value: 'alice' });
  assert.deepEqual(classifyInput('@bob'), { type: 'name', value: 'bob' });
  assert.deepEqual(classifyInput('lns:carol'), { type: 'name', value: 'carol' });
  assert.deepEqual(classifyInput(b58), { type: 'account', value: b58 });
  assert.deepEqual(classifyInput(`Public/${b58}`), { type: 'account', value: b58 });
  assert.deepEqual(classifyInput(hex), { type: 'account', value: b58 });
  assert.deepEqual(classifyInput(`0x${hex}`), { type: 'account', value: b58 });
  assert.deepEqual(classifyInput(zeroB58), { type: 'account', value: zeroB58 });
  assert.throws(() => classifyInput('Public/alice'), /address/);
  assert.throws(() => classifyInput('!!'), /address/);
  assert.equal(grouped(1234567n), '1,234,567');
});

test('amount formatting uses whole units (0 decimals) for LEZ by default, base units for unlisted tokens, and claimable for cancelled', () => {
  assert.equal(amountText(0n), '0 LEZ');
  assert.equal(amountText(1_600_675n), '1,600,675 LEZ');
  assert.equal(amountText(1_000_000_000n, undefined, 9), '1 LEZ');
  assert.equal(amountText(94_138_000n, undefined, 9), '0.094138 LEZ');
  assert.equal(amountText(1_500_000_000_000n, undefined, 9), '1,500 LEZ');
  assert.equal(amountText(1_000_000n, '07'.repeat(32)), '1,000,000 base units');

  const tokenSchedule = { ...state('linear').schedule, token: '07'.repeat(32) };
  assert.equal(describeSchedule(tokenSchedule, 500).total, '1,000 base units');
  assert.equal(describeSchedule(tokenSchedule, 500).claimable, '500 base units');

  const cancelled = state('cancelled').schedule; // vestedAtCancel = 500n, claimed = 250n
  assert.match(describeSchedule(cancelled, 9999).cancelled, /250 LEZ still claimable/);
  const claimedOut = { ...cancelled, claimed: 500n };
  assert.match(describeSchedule(claimedOut, 9999).cancelled, /\(0 LEZ still claimable\)/);
});

test('nextUnlock waits for claimable to grow, respects lastTime, and stops when fully claimed', () => {
  const sparse = {
    ...state('linear').schedule,
    total: 10n,
    claimed: 0n,
    start: 0,
    end: 10_000,
    lastTime: 0n,
  };
  assert.deepEqual(nextUnlock(sparse, 5_000), { at: 6_000n, text: 'unlocking evenly' });
  assert.deepEqual(nextUnlock({ ...sparse, claimed: 2n }, 5_000), { at: 6_000n, text: 'unlocking evenly' });
  assert.deepEqual(nextUnlock({ ...sparse, claimed: 10n }, 5_000), { at: null, text: 'fully claimed' });

  // Cliff schedule with lastTime already past cliff must not show the past cliff.
  const pastCliff = { ...state('cliff').schedule, lastTime: 500n };
  assert.deepEqual(nextUnlock(pastCliff, 200), { at: 501n, text: 'unlocking evenly' });
});

test('viewer follows LNS forwards via resolveUsing', () => {
  const viewerSrc = readFileSync(new URL('../viewer.mjs', import.meta.url), 'utf8');
  assert.ok(viewerSrc.includes('lns.resolveUsing('), 'viewer.mjs must call lns.resolveUsing');
  assert.ok(!viewerSrc.includes('lns.resolveName('), 'viewer.mjs must not call lns.resolveName');
  assert.equal(forwardOf({ name: 'alice', texts: { forward: 'Bob.LEZ' } }), 'bob');
  assert.equal(forwardOf({ name: 'alice', texts: { forward: 'alice' } }), null);
});

test('configAddress, decodeConfigState, and fail-closed checkScheduleAsset', async () => {
  const progA = 'H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN';
  const progB = '2kgxMAueD56gK2tArRA4ziFFw1Hz4W6njVZWGNJXHeM2';
  const canon = 'DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD';
  const rogue = base58Encode(new Uint8Array(32).fill(0x91));

  const cfgA = await configAddress(progA);
  assert.equal(cfgA, await configAddress(progA));
  assert.notEqual(cfgA, progA);
  assert.notEqual(cfgA, await configAddress(progB));

  const raw = new Uint8Array(34);
  raw[0] = CONFIG_STATE_TAG;
  raw[1] = CONFIG_VERSION;
  raw.fill(0x55, 2);
  const decoded = decodeConfigState(raw);
  assert.equal(decoded.tag, CONFIG_STATE_TAG);
  assert.equal(decoded.version, CONFIG_VERSION);
  assert.equal(decoded.tokenProgram, base58Encode(new Uint8Array(32).fill(0x55)));

  const badTag = new Uint8Array(raw);
  badTag[0] = 1;
  assert.throws(() => decodeConfigState(badTag), /unexpected config state/);

  // Native schedule passes even before config is initialized.
  assert.deepEqual(checkScheduleAsset({ kind: 'native' }, null, canon), {
    ok: true, reason: '', tokenProgram: '',
  });
  // Token schedule fails closed when config is uninitialized.
  const uninit = checkScheduleAsset({ kind: 'token', program: canon }, null, canon);
  assert.equal(uninit.ok, false);
  assert.ok(uninit.reason.startsWith(NON_CANONICAL_TOKEN_MSG));
  // Token schedule fails when schedule's token program != canonical.
  const bad = checkScheduleAsset({ kind: 'token', program: rogue }, { tokenProgram: canon }, canon);
  assert.equal(bad.ok, false);
  assert.ok(bad.reason.startsWith(NON_CANONICAL_TOKEN_MSG));
  // Token schedule fails when profile mismatches on-chain config.
  const mismatch = checkScheduleAsset({ kind: 'token', program: canon }, { tokenProgram: canon }, rogue);
  assert.equal(mismatch.ok, false);
  assert.ok(mismatch.reason.startsWith(NON_CANONICAL_TOKEN_MSG));
  // Canonical token schedule passes.
  assert.deepEqual(checkScheduleAsset({ kind: 'token', program: canon }, { tokenProgram: canon }, canon), {
    ok: true, reason: '', tokenProgram: canon,
  });

  const viewerSrc = readFileSync(new URL('../viewer.mjs', import.meta.url), 'utf8');
  assert.ok(viewerSrc.includes('checkScheduleAsset('));
  assert.ok(viewerSrc.includes('configAddress('));
});

test('both Vest deployments are read: the current one first, the earlier one on its own token program', async () => {
  const profile = JSON.parse(readFileSync(new URL('../network.json', import.meta.url), 'utf8'));
  const NEW = 'Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE';
  const OLD = 'H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN';
  const FWX = 'FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y';
  const DTF = 'DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD';
  const both = deploymentsOf(profile);
  assert.deepEqual(both.map((d) => [d.program, d.tokenProgram, d.earlier]), [[NEW, FWX, false], [OLD, DTF, true]]);
  assert.equal(both[1].label, 'Earlier Vest (VESTTEST)');
  assert.equal(both[1].floor, 2690);
  // The page's field holding the current program reads both; holding the earlier one reads it
  // alone, still on its own token program.
  assert.deepEqual(deploymentsOf(profile, NEW).map((d) => d.program), [NEW, OLD]);
  assert.deepEqual(deploymentsOf(profile, OLD).map((d) => [d.program, d.tokenProgram, d.earlier]), [[OLD, DTF, true]]);
  // Another node than the profile's: the field's program only, nothing pinned.
  assert.deepEqual(deploymentsOf(profile, NEW, false), [{ program: NEW, tokenProgram: '', floor: null, earlier: false, label: '' }]);
  assert.deepEqual(deploymentsOf(null, ''), []);
  // An earlier entry without a label is called Earlier Vest; one repeating the current program is dropped.
  const plain = { programs: { vesting: { id: NEW, floor_block: 12604 }, token: FWX, vesting_legacy: [{ id: OLD, token: DTF }, { id: NEW }] } };
  assert.deepEqual(deploymentsOf(plain).map((d) => [d.program, d.floor, d.label]), [[NEW, 12604, ''], [OLD, null, EARLIER_VEST]]);
  assert.match(deploymentLine(both[1]), /^Earlier Vest \(VESTTEST\) \(H4BEP7.*\): its schedules can still be claimed and cancelled; no new schedule is made there\.$/);
  assert.equal(deploymentLine(both[0]), `Current Vest (${NEW})`);

  // Each deployment's token schedules are checked against its own token program.
  const cfg = (tokenProgram) => ({ tag: CONFIG_STATE_TAG, version: CONFIG_VERSION, tokenProgram });
  const oldAsset = { kind: 'token', program: DTF, definition: '62'.repeat(32) };
  assert.equal(checkScheduleAsset(oldAsset, cfg(DTF), both[1].tokenProgram).ok, true);
  assert.equal(checkScheduleAsset(oldAsset, cfg(DTF), both[0].tokenProgram).ok, false);
  const newAsset = { kind: 'token', program: FWX, definition: '62'.repeat(32) };
  assert.equal(checkScheduleAsset(newAsset, cfg(FWX), both[0].tokenProgram).ok, true);
});

test('Vest 0.10.3: listed tokens show in whole tokens with their symbol, the same as the app', () => {
  const profile = JSON.parse(readFileSync(new URL('../network.json', import.meta.url), 'utf8'));
  const tokens = tokensOf(profile);
  assert.deepEqual(tokens.map((t) => [t.symbol, t.decimals]), [['TKNA', 18], ['TKNB', 18], ['COLLATERAL', 18], ['VESTTEST', 0], ['Names', 0]]);
  // TKNA HmECYn… as a schedule names it (hex).
  const TKNA = '044b4d1cae0af8fc3ab2adf709be6159f40e01bd2ebb04ffd6befb509fc537a8';
  assert.equal(tokens[0].definition, TKNA);
  assert.equal(amountText(100n * 10n ** 18n, TKNA, 0, tokens), '100 TKNA');
  assert.equal(amountText(15n * 10n ** 17n, TKNA, 0, tokens), '1.5 TKNA');
  assert.equal(amountText(5n, TKNA, 0, tokens), '0.000000000000000005 TKNA');
  assert.equal(amountText(50_000_000n, tokens[3].definition, 0, tokens), '50,000,000 VESTTEST');
  assert.equal(amountText(100n, '07'.repeat(32), 0, tokens), '100 base units');
  assert.equal(fromBase(1_234_567n * 10n ** 18n, 18), '1,234,567');
  const tkna = { ...state('linear').schedule, token: TKNA, total: 1000n * 10n ** 18n };
  assert.equal(describeSchedule(tkna, 0, 0, tokens).total, '1,000 TKNA');
  // Bad entries are left out.
  assert.deepEqual(tokensOf({ tokens: [{ symbol: 'X', definitionId: 'nope', decimals: 1 }, { symbol: 'LEZ', definitionId: 'HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb', decimals: 1 }, { symbol: 'Y', definitionId: 'HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb', decimals: 1.5 }] }), []);
  assert.deepEqual(tokensOf(null), []);
  const page = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  assert.ok(page.includes('tokens: sameRpc ? tokensOf(profile) : []'));
});
