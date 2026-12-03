// Account helpers: ids from public keys, base58 formatting, PDA derivation and known programs.
// Follows lee_core::account (LEZ v0.4.1) and the explorer's decode.js. Zero runtime dependencies.
// SPDX-License-Identifier: MIT OR Apache-2.0

import { base58Decode, base58Encode, concat, fromHex, pad32, sha256, utf8 } from './util.js';

/** AccountId [0; 32]: the native coin program. */
export const NATIVE_PROGRAM = '11111111111111111111111111111111';
/** AccountId [0xFE; 32]: the program loader. */
export const LOADER_PROGRAM = 'JAQ5MVHbCkSYRzXunsrNuM2m1LS859PGveHfoYPAmcvZ';
/** LEZ v0.4.1 system programs live at PDA([0xFD; 32], sha256("/LEE/SystemUpgrader/v1/Name" || name)):
 * the clock's program (name "clock"), and the account holding its state. Checked on the official
 * testnet 2026-12-02 (rc3's built-in clock id was 2hwaRW8s…). */
export const CLOCK_PROGRAM = '7timEoFDdtDAjQdKWNB5GFAHBAtZy6j1hfu6UKvjoki2';
export const CLOCK_ACCOUNT = '4BdcjoXkq786TMWcBGGHqcxeLYMZmn17rL4eM9ZyRWNT';

const PUBLIC_ID_PREFIX = pad32('/LEE/v0.3/AccountId/Public/');
const SCHNORR_ID_PREFIX = pad32('/LEE/v0.3/AccountId/Public/Schn/');
const PDA_PREFIX = pad32('/LEE/v0.2/AccountId/PDA/');

export const formatAccount = (bytes) => base58Encode(bytes);

export function parseAccount(text) {
  const bytes = base58Decode(String(text).trim());
  if (!bytes || bytes.length !== 32) throw new Error('an account id is 32 base58 bytes');
  return bytes;
}

export const isAccount = (text) => {
  try { parseAccount(text); return true; } catch { return false; }
};

/**
 * The public account id of a signer's initial key (LEZ v0.4.1 `AccountId::for_initial_key`).
 * Accepts either a 32-byte Schnorr public key or a 33-byte Borsh `InitialKey::Schnorr`
 * (`0x00 || 32-byte key`) as Uint8Array or hex.
 */
export async function accountOfInitialKey(initialKey) {
  const raw = typeof initialKey === 'string' ? fromHex(initialKey) : initialKey;
  let key;
  if (raw.length === 32) {
    key = raw;
  } else if (raw.length === 33 && raw[0] === 0) {
    key = raw.subarray(1);
  } else {
    throw new Error('an initial key is 32 bytes (Schnorr key) or 33 bytes (0x00 + Schnorr key)');
  }
  const commitment = await sha256(SCHNORR_ID_PREFIX, key);
  return base58Encode(await sha256(PUBLIC_ID_PREFIX, commitment));
}

/** Alias of `accountOfInitialKey` for a 32-byte Schnorr public key (LEZ v0.4.1). */
export const accountOfKey = accountOfInitialKey;

/** SPEL compute_pda seed helper: UTF-8 zero-padded to 32 bytes. */
export const seedStr = (text) => pad32(text);

/** sha256 of concatenated 32-byte seed components. */
export async function combine(parts) {
  if (!parts.length) throw new Error('a PDA needs at least one component');
  for (const part of parts) if (part.length !== 32) throw new Error('a PDA seed part is not 32 bytes');
  return sha256(...parts);
}

/** `sha256(PDA_PREFIX ‖ program ‖ seed)` → base58 account id (for_public_pda). */
export async function derivePda(program, seed) {
  const programBytes = typeof program === 'string' ? parseAccount(program) : program;
  const seedBytes = typeof seed === 'string' ? utf8.encode(seed) : seed;
  if (seedBytes.length !== 32) throw new Error('a PDA seed is 32 bytes');
  return base58Encode(await sha256(PDA_PREFIX, programBytes, seedBytes));
}

/** The built-in program id from a name: sha256('/LEE-BuiltinProgram/v1/AccountId' ‖ name). */
export async function builtinProgram(name) {
  const prefix = pad32('/LEE-BuiltinProgram/v1/AccountId');
  return base58Encode(await sha256(prefix, utf8.encode(name)));
}

/** Short display form, keeping the prefix and suffix. */
export function shortAccount(text, size = 6) {
  const value = String(text);
  return value.length <= size * 2 + 1 ? value : `${value.slice(0, size)}…${value.slice(-4)}`;
}

export { concat };
