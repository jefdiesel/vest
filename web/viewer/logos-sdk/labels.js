// Built-in LEZ programs. Deployed application program IDs (LNS registry, vesting, token, NFT)
// come from the active network profile (`network.json`), never hard-coded constants here.
// SPDX-License-Identifier: MIT OR Apache-2.0

export const NATIVE_PROGRAM = '11111111111111111111111111111111';
export const LOADER_PROGRAM = 'JAQ5MVHbCkSYRzXunsrNuM2m1LS859PGveHfoYPAmcvZ';
export const FEE_PROGRAM = '2TsGdKDWTY92X4vSBZzjzemZpThhyqNEdZJj3xBrQ9AZ';
export const CLOCK_PROGRAM = '2hwaRW8sMnyKLLRbDRw8k68tiv9bnfq98oxcdtcp157Z';

const BUILT_IN = 'Built into LEZ';

export const LABELS = {
  [NATIVE_PROGRAM]: { name: 'Native coin', by: BUILT_IN },
  [LOADER_PROGRAM]: { name: 'Program loader', by: BUILT_IN },
  [FEE_PROGRAM]: { name: 'Fees', by: BUILT_IN },
  [CLOCK_PROGRAM]: { name: 'Clock', by: BUILT_IN },
  '5NbpF2r22SE97w1PhFcy5JBwfRrRrUvJToLzUR94EtyW': { name: 'Sequencer stake', by: BUILT_IN },
};

export const labelOf = (program) => LABELS[program] || null;
