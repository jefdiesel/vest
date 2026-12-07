// DOM wiring for the static vesting viewer. All chain reads go through the vendored logos-sdk-js;
// all decoding and maths are in logic.mjs. No build step, no writes.
// SPDX-License-Identifier: MIT OR Apache-2.0

import { Client } from './logos-sdk/rpc.js';
import { clock, lns } from './logos-sdk/index.js';
import { toHex } from './logos-sdk/util.js';
import {
  amountText, checkScheduleAsset, classifyInput, configAddress, decodeConfigState,
  decodeScheduleState, decodeVestingEvent, describeSchedule, scheduleAddress,
} from './logic.mjs';

/** Load the active network profile (`./network.json` by default). */
export async function loadProfile(url = './network.json') {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`Could not load network profile (${response.status})`);
  return response.json();
}

function normalizeHex(value) {
  if (typeof value === 'string') return value.trim().replace(/^0x/i, '').toLowerCase();
  if (Array.isArray(value)) return toHex(Uint8Array.from(value));
  return '';
}

async function verifyChain(client, { zoneId, channelId }) {
  if (channelId) {
    const served = normalizeHex(await client.call('getChannelId', []));
    const want = normalizeHex(channelId);
    if (served && served !== want) {
      throw new Error(`Node serves channel ${served}, not expected ${want}.`);
    }
  }
  if (zoneId) {
    const served = normalizeHex(await client.call('getZoneId', []));
    const want = normalizeHex(zoneId);
    if (served && served !== want) {
      throw new Error(`Node serves zone ${served}, not expected ${want}.`);
    }
  }
}

function actorState(value, program) {
  const states = value?.data?.actor_states ?? value?.data?.shards ?? {};
  const bytes = states[program];
  return bytes ? Uint8Array.from(bytes) : null;
}

async function readState(client, program, account) {
  const value = await client.call('getAccountView', [{ account_id: account, program_account_id: program }]);
  const bytes = actorState(value, program);
  return bytes && bytes.length ? decodeScheduleState(bytes) : null;
}

async function readConfig(client, program) {
  const cfg = await configAddress(program);
  const value = await client.call('getAccountView', [{ account_id: cfg, program_account_id: program }]);
  const bytes = actorState(value, program);
  return bytes && bytes.length ? decodeConfigState(bytes) : null;
}

/** Event history is best effort: some LEZ RPCs do not serve getEvents at all. */
async function readEvents(client, program, schedule) {
  const shapes = [[program], [{ program_account_id: program }], []];
  for (const params of shapes) {
    try {
      const result = await client.call('getEvents', params);
      const groups = Array.isArray(result) ? result : [];
      const entries = groups.flatMap((group) => (Array.isArray(group?.events) ? group.events : [group]));
      const events = [];
      for (const entry of entries) {
        const eventProgram = entry?.account_id ?? entry?.program_account_id;
        if (eventProgram && eventProgram !== program) continue;
        if (!entry?.event?.data) continue;
        try {
          const decoded = decodeVestingEvent(Uint8Array.from(entry.event.data));
          if (decoded.schedule === schedule) events.push(decoded.event);
        } catch { /* not one of our events */ }
      }
      if (events.length) return { available: true, events };
    } catch { /* this RPC does not serve getEvents; try the next shape */ }
  }
  return { available: false, events: [] };
}

function table(rows) {
  const element = document.createElement('table');
  for (const [key, value] of rows) {
    const row = element.insertRow();
    const name = row.insertCell(); name.textContent = key;
    const cell = row.insertCell(); cell.textContent = String(value);
  }
  return element;
}

function showSchedule(schedule, details, history, container, nativeDecimals, tokenProgram = '') {
  const card = document.createElement('section');
  card.className = 'card';
  const rows = [
    ['Kind', details.kind], ['Total', details.total], ['Unlocked now', details.vested],
    ['Claimed', details.claimed], ['Claimable', details.claimable], ['Locked', details.locked],
    ['Next unlock', details.nextUnlock], ['Cancelled', details.cancelled],
    ['Transferable', details.transferable], ['Creator', details.creator],
    ['Receives', details.beneficiary], ['Network time', details.lastTime],
  ];
  if (tokenProgram) {
    rows.splice(1, 0, ['Token program', `${tokenProgram} (canonical)`]);
  }
  card.append(table(rows));
  const heading = document.createElement('h2');
  heading.textContent = 'Event history';
  card.append(heading);
  if (!history.available) {
    const note = document.createElement('p');
    note.className = 'note';
    note.textContent = 'This node cannot show past events; the schedule above still comes from the chain.';
    card.append(note);
  } else if (history.events.length === 0) {
    card.append(Object.assign(document.createElement('p'), { textContent: 'No events for this schedule.' }));
  } else {
    const list = document.createElement('ul');
    for (const event of history.events) {
      const item = document.createElement('li');
      item.textContent = `${event.name} at ${new Date(Number(event.at)).toISOString()}${event.amount !== undefined ? ` · ${amountText(event.amount, schedule.token, nativeDecimals)}` : ''}${event.toPrivate !== undefined ? ` · ${event.toPrivate ? 'private' : 'public'}` : ''}`;
      list.append(item);
    }
    card.append(list);
  }
  container.append(card);
}

export async function run({ rpcUrl, program, tokenProgram = '', lnsProgram, zoneId, channelId, nativeDecimals = 0, input, nonce, status, result }) {
  if (!rpcUrl) throw new Error('Enter a node RPC address (or load network.json).');
  if (!program) {
    throw new Error('No vesting program is configured for this network yet. Enter a deployed vesting program ID.');
  }
  const client = new Client({ url: rpcUrl, ratePerSec: 4, burst: 1 });
  if (zoneId || channelId) {
    status.textContent = 'Checking network zone…';
    await verifyChain(client, { zoneId, channelId });
  }
  const kind = classifyInput(input);
  let account = kind.value;

  if (kind.type === 'name') {
    if (!lnsProgram) throw new Error('No LNS registry program is configured in the network profile. Enter an address instead.');
    status.textContent = `Resolving ${kind.value}…`;
    const record = await lns.resolveUsing(client, lnsProgram, kind.value);
    account = lns.publicView(record)?.publicAccount;
    if (!account) throw new Error(`No public account is published on that LNS name. Enter the address instead.`);
  }

  status.textContent = 'Reading chain state…';
  let state = await readState(client, program, account);
  if (!state && nonce) {
    status.textContent = 'Finding the schedule from its creator…';
    account = await scheduleAddress(program, account, nonce);
    state = await readState(client, program, account);
  }
  if (!state) {
    throw new Error('No schedule found at that address. Enter its address, or the creator and label.');
  }
  if (!state.schedule) throw new Error('The schedule is still being created. Try again in a moment.');

  let canonicalTokenProgram = '';
  if (state.asset?.kind === 'token') {
    status.textContent = 'Checking canonical token program…';
    const onChainConfig = await readConfig(client, program);
    const assetCheck = checkScheduleAsset(state.asset, onChainConfig, tokenProgram);
    if (!assetCheck.ok) {
      result.replaceChildren();
      const card = document.createElement('section');
      card.className = 'card';
      const msg = document.createElement('p');
      msg.className = 'err';
      msg.textContent = assetCheck.reason;
      card.append(msg);
      result.append(card);
      status.textContent = assetCheck.reason;
      status.className = 'err';
      return;
    }
    canonicalTokenProgram = assetCheck.tokenProgram;
  }

  status.textContent = 'Reading clock and events…';
  let now = Date.now();
  try { now = (await clock.read(client)).timestamp; } catch { /* fall back to local time */ }
  const history = await readEvents(client, program, account);
  result.replaceChildren();
  showSchedule(state.schedule, describeSchedule(state.schedule, now, nativeDecimals), history, result, nativeDecimals, canonicalTokenProgram);
  status.textContent = `Account ${account} · program ${program}`;
}
