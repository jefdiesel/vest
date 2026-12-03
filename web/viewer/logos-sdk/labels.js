// Built-in LEZ programs. Deployed application program IDs (LNS registry, vesting, token, NFT)
// come from the active network profile (`network.json`), never hard-coded constants here.
// SPDX-License-Identifier: MIT OR Apache-2.0

export const NATIVE_PROGRAM = '11111111111111111111111111111111';
export const LOADER_PROGRAM = 'JAQ5MVHbCkSYRzXunsrNuM2m1LS859PGveHfoYPAmcvZ';
// LEZ v0.4.1 system programs: PDA([0xFD; 32], sha256("/LEE/SystemUpgrader/v1/Name" || name)).
export const FEE_PROGRAM = 'A4mG7xw3u7HTf93mshirDTaxTNRe1XoxsNULwTdHEagv';
export const CLOCK_PROGRAM = '7timEoFDdtDAjQdKWNB5GFAHBAtZy6j1hfu6UKvjoki2';
export const BRIDGE_PROGRAM = 'FWNkCaAi28cvmPWSyGKyrXrpzBcKDnws79b2oihTkTbB';
export const STAKE_PROGRAM = 'Eh9qoActBRwoXhy6A2taVbanTVTCRnggNP9yfJSBkE9x';

const BUILT_IN = 'Built into LEZ';

export const LABELS = {
  [NATIVE_PROGRAM]: { name: 'Native coin', by: BUILT_IN },
  [LOADER_PROGRAM]: { name: 'Program loader', by: BUILT_IN },
  [FEE_PROGRAM]: { name: 'Fees', by: BUILT_IN },
  [CLOCK_PROGRAM]: { name: 'Clock', by: BUILT_IN },
  [BRIDGE_PROGRAM]: { name: 'Bridge', by: BUILT_IN },
  [STAKE_PROGRAM]: { name: 'Sequencer stake', by: BUILT_IN },
};

export const labelOf = (program) => LABELS[program] || null;
