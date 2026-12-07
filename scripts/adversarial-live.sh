#!/bin/bash
# Live adversarial and same-block concurrency harness for the vesting program (RFP-017 milestone 3).
# Modelled on scripts/pub-smoke.sh. Against a network RPC given as $1 (or $RPC):
#   1. Sends each refusal for real with --allow-revert so the program (not the CLI or wallet
#      dry-run) executes and reverts on chain, then checks the escrow balance and schedule state
#      are unchanged.
#   2. Exercises same-block concurrency: two claims on one schedule sent back to back without
#      waiting, and a beneficiary claim racing a creator cancel, verifying exact escrow totals.
#
# Usage:
#   scripts/adversarial-live.sh <RPC_URL>
#
# Environment:
#   V, W, WC, C, WB, B, B2   same as scripts/pub-smoke.sh (CLI binary, work dir, creator wallet/acct,
#                            beneficiary wallet + two funded public accounts, all hex)
#   VP                       deployed vesting program id (hex), or VESTING_ELF to deploy one
#   ZONE_ID                  optional 64-hex LEZ v0.4.1 zone id (passed via --zone-id)
set -uo pipefail
RPC=${1:-${RPC:-}}
if [ -z "$RPC" ]; then
  echo "usage: $0 <RPC_URL>" >&2
  exit 2
fi
: "${V:?}" "${W:?}" "${WC:?}" "${C:?}" "${WB:?}" "${B:?}" "${B2:?}"
mkdir -p "$W"
RES=$W/RESULTS.txt
MAP=$W/ids.json
export LEE_WALLET_PASSWORD=
zone=()
[ -n "${ZONE_ID:-}" ] && zone=(--zone-id "$ZONE_ID")
c() { "$V" --network "$RPC" --wallet "$WC" ${zone[@]+"${zone[@]}"} "$@"; }
b() { "$V" --network "$RPC" --wallet "$WB" ${zone[@]+"${zone[@]}"} "$@"; }
nowms() { echo $(( $(date +%s) * 1000 )); }
fail=0

# r NAME want(ok|fail) cmd...: same log format as scripts/pub-smoke.sh.
r() {
  local name=$1 want=$2; shift 2
  local out; out=$("$@" 2>&1); local rc=$?
  local got=ok; [ $rc = 0 ] || got=fail
  local verdict=PASS; [ "$got" = "$want" ] || { verdict=FAIL; fail=1; }
  { echo "== $(date -u +%T) $name ($verdict: want $want, got $got)"; echo "$out"; } >> "$W/log.txt"
  local tx; tx=$(echo "$out" | grep -oE 'lez: tx [0-9a-f]{64} applied in block [0-9]+ \(timestamp [0-9]+\)' | tail -1 | awk '{print $3, "block", $7, "clock", $9}' | tr -d ')')
  local line; line=$(echo "$out" | grep -E '^(claimed [0-9]|refunded|created schedule|signalled|error:|schedule .* is now|beneficiary of|program |image |claimable now|cancelled at|transaction [0-9a-f]{64} was included)' | head -3 | tr '\n' ' ')
  echo "$verdict $name ${tx:+tx $tx} :: $line" | tee -a "$RES"
  LAST_OUT=$out
}

# Stable state fields of `show` (omits time-dependent `claimable now` and `next unlock`).
state_fingerprint() {
  b "${common[@]}" show "$1" 2>/dev/null | grep -E '^(total:|claimed:|beneficiary:|cancelable:|transferable:|cancelled at)'
}

escrow_balance() {
  local addr; addr=$(c "${common[@]}" address "$1" 2>/dev/null)
  c "${common[@]}" balance "$addr" 2>/dev/null | awk '{print $2}'
}

# r_revert NAME schedule_id cmd...: sends a refusal for real (--allow-revert), verifies the tx was
# included and reverted on chain, and checks both escrow balance and schedule state are unchanged.
r_revert() {
  local name=$1 sched=$2; shift 2
  local bal_before fp_before out rc bal_after fp_after tx_info verdict reason
  bal_before=$(escrow_balance "$sched")
  fp_before=$(state_fingerprint "$sched")
  out=$("$@" --allow-revert 2>&1); rc=$?
  bal_after=$(escrow_balance "$sched")
  fp_after=$(state_fingerprint "$sched")
  tx_info=$(echo "$out" | grep -oE 'transaction [0-9a-f]{64} was included in block [0-9]+ but reverted' | tail -1)
  verdict=PASS
  reason=""
  if [ "$rc" = 0 ]; then
    verdict=FAIL; reason="unexpectedly succeeded"
  elif [ -z "$tx_info" ]; then
    verdict=FAIL; reason="not included/reverted on chain"
  elif [ "$bal_before" != "$bal_after" ]; then
    verdict=FAIL; reason="escrow changed ($bal_before -> $bal_after)"
  elif [ "$fp_before" != "$fp_after" ]; then
    verdict=FAIL; reason="schedule state changed"
  else
    reason="reverted on chain, escrow unchanged ($bal_after)"
  fi
  [ "$verdict" = PASS ] || fail=1
  {
    echo "== $(date -u +%T) $name ($verdict: $reason)"
    echo "escrow: $bal_before -> $bal_after"
    echo "$out"
  } >> "$W/log.txt"
  local tx_short
  tx_short=$(echo "$tx_info" | awk '{print $2, "block", $6}')
  echo "$verdict $name ${tx_short:+tx $tx_short} :: $reason" | tee -a "$RES"
  LAST_OUT=$out
}

wait_claimable() {
  for _ in $(seq 1 60); do
    b "${common[@]}" claimable "$1" 2>/dev/null | grep -qE '^claimable now: [1-9]' && return 0
    sleep 10
  done
  return 1
}

id() { echo "$LAST_OUT" | grep -oE 'created schedule [0-9]+' | head -1 | awk '{print $3}'; }
field() { echo "$1" | sed -n "s/^$2: //p" | head -1; }
ZERO=0000000000000000000000000000000000000000000000000000000000000000

if [ -z "${VP:-}" ]; then
  r deploy-vesting ok c deploy --elf "$VESTING_ELF" --payer "$C"
  VP=$(echo "$LAST_OUT" | sed -n 's/^program //p'); [ -n "$VP" ] || exit 1
fi
echo "$VP" > "$W/program.hex"
common=(--program "$VP" --lez-map "$MAP")

echo "== 1. On-chain refusals (--allow-revert): every refusal must revert with escrow unchanged"
NOW=$(nowms)
# Cliff+linear with cliff 180s in the future so pre-cliff and wrong-authority refusals land before cliff.
r create-cliff-adv ok c "${common[@]}" create \
  --creator "$C" --beneficiary "$B" --token "$ZERO" --total 300000 \
  --kind cliff-linear --start "$NOW" --cliff $((NOW+180000)) --end $((NOW+600000)) \
  --transferable true
K=$(id)

r_revert revert-claim-before-cliff "$K" b "${common[@]}" claim "$K" --yes
r_revert revert-cancel-wrong-authority "$K" b "${common[@]}" cancel "$K" --as-account "$B"
r_revert revert-transfer-wrong-authority "$K" c "${common[@]}" transfer "$K" "$B2" --as-account "$C"

# Milestone schedule for wrong-authority signal, double signal, non-beneficiary claim, cancel irrevocable.
r create-milestone-adv ok c "${common[@]}" create \
  --creator "$C" --beneficiary "$B" --token "$ZERO" --total 200000 \
  --kind milestone --tranche 100000 --tranche 100000 --transferable true
M=$(id)

r_revert revert-signal-wrong-authority "$M" b "${common[@]}" signal-milestone "$M" 0 --as-account "$B"
r signal-0-legit ok c "${common[@]}" signal-milestone "$M" 0 --as-account "$C"
r_revert revert-double-signal "$M" c "${common[@]}" signal-milestone "$M" 0 --as-account "$C"
r_revert revert-claim-non-beneficiary "$M" b "${common[@]}" claim "$M" --as-account "$B2" --yes
r make-irrevocable-legit ok c "${common[@]}" make-irrevocable "$M" --as-account "$C"
r_revert revert-cancel-irrevocable "$M" c "${common[@]}" cancel "$M" --as-account "$C"

echo "== 2. Same-block concurrency: two claims on one schedule back to back without waiting"
NOW=$(nowms)
r create-race-claims ok c "${common[@]}" create \
  --creator "$C" --beneficiary "$B" --token "$ZERO" --total 400000 \
  --kind linear --start $((NOW-60000)) --end $((NOW+600000))
R1=$(id)
wait_claimable "$R1"

# Send both claims back to back without waiting for confirmation.
b "${common[@]}" claim "$R1" --yes > "$W/race1-a.out" 2>&1 &
pid1=$!
b "${common[@]}" claim "$R1" --yes > "$W/race1-b.out" 2>&1 &
pid2=$!
wait "$pid1"; rc1=$?
wait "$pid2"; rc2=$?

out1=$(cat "$W/race1-a.out")
out2=$(cat "$W/race1-b.out")
blk1=$(echo "$out1" | grep -oE 'block [0-9]+' | tail -1 | awk '{print $2}')
blk2=$(echo "$out2" | grep -oE 'block [0-9]+' | tail -1 | awk '{print $2}')
show_r1=$(b "${common[@]}" show "$R1" 2>&1)
claimed_r1=$(field "$show_r1" "claimed")
escrow_r1=$(escrow_balance "$R1")

verdict=PASS
reason=""
if [ "$rc1" != 0 ] && [ "$rc2" != 0 ]; then
  verdict=FAIL; reason="both racing claims failed"
elif [ -z "$claimed_r1" ] || [ -z "$escrow_r1" ]; then
  verdict=FAIL; reason="could not read post-race state"
elif [ $((claimed_r1 + escrow_r1)) -ne 400000 ]; then
  verdict=FAIL; reason="conservation broken: claimed($claimed_r1)+escrow($escrow_r1)!=400000"
elif [ "$claimed_r1" -le 0 ] || [ "$claimed_r1" -gt 400000 ]; then
  verdict=FAIL; reason="claimed out of bounds ($claimed_r1)"
else
  same_blk="different blocks (${blk1:-?}, ${blk2:-?})"
  [ -n "$blk1" ] && [ "$blk1" = "$blk2" ] && same_blk="same block $blk1"
  reason="rc=($rc1,$rc2) $same_blk; claimed=$claimed_r1 escrow=$escrow_r1 total=400000"
fi
[ "$verdict" = PASS ] || fail=1
{
  echo "== $(date -u +%T) race-two-claims ($verdict: $reason)"
  echo "--- claim A (rc=$rc1) ---"; echo "$out1"
  echo "--- claim B (rc=$rc2) ---"; echo "$out2"
  echo "--- show R1 ---"; echo "$show_r1"
} >> "$W/log.txt"
echo "$verdict race-two-claims :: $reason" | tee -a "$RES"

echo "== 3. Same-block concurrency: a claim racing a cancel on one schedule"
NOW=$(nowms)
r create-race-claim-cancel ok c "${common[@]}" create \
  --creator "$C" --beneficiary "$B" --token "$ZERO" --total 400000 \
  --kind linear --start $((NOW-60000)) --end $((NOW+600000))
R2=$(id)
wait_claimable "$R2"

# Two distinct wallets/signers ($WB claiming, $WC cancelling) sent back to back without waiting.
b "${common[@]}" claim "$R2" --yes > "$W/race2-claim.out" 2>&1 &
pid_claim=$!
c "${common[@]}" cancel "$R2" --as-account "$C" > "$W/race2-cancel.out" 2>&1 &
pid_cancel=$!
wait "$pid_claim"; rc_claim=$?
wait "$pid_cancel"; rc_cancel=$?

out_claim=$(cat "$W/race2-claim.out")
out_cancel=$(cat "$W/race2-cancel.out")
blk_claim=$(echo "$out_claim" | grep -oE 'block [0-9]+' | tail -1 | awk '{print $2}')
blk_cancel=$(echo "$out_cancel" | grep -oE 'block [0-9]+' | tail -1 | awk '{print $2}')
show_r2=$(b "${common[@]}" show "$R2" 2>&1)
claimed_r2=$(field "$show_r2" "claimed")
escrow_r2=$(escrow_balance "$R2")
vested_cancel=$(echo "$show_r2" | sed -n 's/.*vested at cancellation \([0-9][0-9]*\), refund \([0-9][0-9]*\).*/\1/p')
refund_cancel=$(echo "$show_r2" | sed -n 's/.*vested at cancellation \([0-9][0-9]*\), refund \([0-9][0-9]*\).*/\2/p')

verdict=PASS
reason=""
if [ "$rc_cancel" != 0 ] || [ -z "$vested_cancel" ] || [ -z "$refund_cancel" ]; then
  verdict=FAIL; reason="cancel did not settle cleanly (rc_cancel=$rc_cancel)"
elif [ $((vested_cancel + refund_cancel)) -ne 400000 ]; then
  verdict=FAIL; reason="cancel split broken: vested($vested_cancel)+refund($refund_cancel)!=400000"
elif [ "$claimed_r2" -gt "$vested_cancel" ]; then
  verdict=FAIL; reason="overpaid after cancel: claimed($claimed_r2)>vested($vested_cancel)"
elif [ $((claimed_r2 + refund_cancel + escrow_r2)) -ne 400000 ]; then
  verdict=FAIL; reason="conservation broken: claimed($claimed_r2)+refund($refund_cancel)+escrow($escrow_r2)!=400000"
else
  same_blk="different blocks (claim=${blk_claim:-?}, cancel=${blk_cancel:-?})"
  [ -n "$blk_claim" ] && [ "$blk_claim" = "$blk_cancel" ] && same_blk="same block $blk_claim"
  reason="rc=(claim:$rc_claim,cancel:$rc_cancel) $same_blk; claimed=$claimed_r2 vested=$vested_cancel refund=$refund_cancel escrow=$escrow_r2"
fi
[ "$verdict" = PASS ] || fail=1
{
  echo "== $(date -u +%T) race-claim-vs-cancel ($verdict: $reason)"
  echo "--- claim (rc=$rc_claim) ---"; echo "$out_claim"
  echo "--- cancel (rc=$rc_cancel) ---"; echo "$out_cancel"
  echo "--- show R2 ---"; echo "$show_r2"
} >> "$W/log.txt"
echo "$verdict race-claim-vs-cancel :: $reason" | tee -a "$RES"

# If anything remained vested at cancellation, verify beneficiary can claim the exact remainder.
if [ "$verdict" = PASS ] && [ "$claimed_r2" -lt "$vested_cancel" ]; then
  r claim-remainder-after-race ok b "${common[@]}" claim "$R2" --yes
  escrow_final=$(escrow_balance "$R2")
  show_final=$(b "${common[@]}" show "$R2" 2>&1)
  claimed_final=$(field "$show_final" "claimed")
  if [ "$escrow_final" -ne 0 ] || [ $((claimed_final + refund_cancel)) -ne 400000 ]; then
    echo "FAIL race-claim-vs-cancel-settled :: claimed=$claimed_final refund=$refund_cancel escrow=$escrow_final" | tee -a "$RES"
    fail=1
  else
    echo "PASS race-claim-vs-cancel-settled :: claimed=$claimed_final refund=$refund_cancel escrow=0 total=400000" | tee -a "$RES"
  fi
fi

echo "== done (fail=$fail); log $W/log.txt"
exit $fail
