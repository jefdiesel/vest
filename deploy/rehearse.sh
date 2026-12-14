#!/bin/bash
# Rehearses deploy/deploy.sh on a fresh local LEZ v0.4.1 chain (a standalone sequencer on
# loopback), then smoke-tests the deployed program with the vesting CLI.
#
#   CHAIN_BIN=... LOCAL_JSON=... VESTING_CLI=... VESTING_ELF=... [TOKEN_ELF=...] deploy/rehearse.sh [DIR]
#
#   CHAIN_BIN    vest-local-chain (cargo build --release -p vesting-e2e --bin vest-local-chain):
#                a standalone LEZ v0.4.1 sequencer in process
#   LOCAL_JSON   LEZ v0.4.1 lez/sequencer/service/networks/local.json
#   VESTING_CLI  the vesting CLI (--features lez)
#   VESTING_ELF, TOKEN_ELF   guest ELFs to deploy (any build: the rehearsal pins their own ids)
#   PORT         RPC port (default 3972)
# Dev-mode execution (RISC0_DEV_MODE=1). Results in DIR/results.txt (default deploy/rehearsal-run).
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
: "${CHAIN_BIN:?}" "${VESTING_CLI:?}" "${VESTING_ELF:?}" "${LOCAL_JSON:?}"
DIR=${1:-$HERE/rehearsal-run}; PORT=${PORT:-3972}; RPC=http://127.0.0.1:$PORT
export RISC0_DEV_MODE=1 LEE_WALLET_PASSWORD=
rm -rf "$DIR"; mkdir -p "$DIR"; DIR=$(cd "$DIR" && pwd)
RES=$DIR/results.txt; : > "$RES"; T0=$(date +%s); fail=0
el() { local s=$(( $(date +%s) - T0 )); printf '%d:%02d' $((s / 60)) $((s % 60)); }
ok() { echo "PASS [$(el)] $*" | tee -a "$RES"; }
bad() { echo "FAIL [$(el)] $*" | tee -a "$RES"; fail=1; }
b58() { grep -oE "$1/[1-9A-HJ-NP-Za-km-z]{32,44}" | head -1 | cut -d/ -f2; }
ikey() { grep -oE 'initial key [0-9a-f]{64,66}' | head -1 | awk '{print $3}'; }
vc() { local w=$1; shift; "$VESTING_CLI" --network "$RPC" --wallet "$w" --state "$DIR/st.json" --lez-map "$DIR/ids-$(basename "$w").json" --names "$DIR/names.json" "$@"; }

# 1. chain
"$CHAIN_BIN" "$DIR" "$PORT" "$LOCAL_JSON" > "$DIR/seq.log" 2>&1 &
SEQ_PID=$!; trap 'kill -INT $SEQ_PID 2>/dev/null' EXIT
for _ in $(seq 1 60); do curl -sf -m 2 -X POST "$RPC" -H 'Content-Type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getLastBlockId","params":[]}' >/dev/null && break; sleep 2; done
curl -sf -m 2 -X POST "$RPC" -H 'Content-Type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getZoneId","params":[]}' > "$DIR/zone.json" && ok "chain up at $RPC (zone $(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["result"])' "$DIR/zone.json"))" || { bad "chain did not start"; tail -20 "$DIR/seq.log"; exit 1; }
CHANNEL=$(curl -sf -X POST "$RPC" -H 'Content-Type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getChannelId","params":[]}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"])')

# 2. a funder (LEZ's published local-test key) and the deployer wallet with its payer
KEY=$("$HERE/../scripts/lez-test-key.sh") || exit 1
vc "$DIR/funder" wallet init --allow-empty-password > "$DIR/funder-init.out" 2>&1
vc "$DIR/funder" wallet account import public --secret "$KEY" > "$DIR/funder.out" 2>&1; unset KEY
FUNDER=$(b58 Public < "$DIR/funder.out")
mkdir -p "$DIR/deployer"; chmod 700 "$DIR/deployer"
vc "$DIR/deployer" wallet init --allow-empty-password > "$DIR/deployer-init.out" 2>&1
vc "$DIR/deployer" wallet account new public > "$DIR/payer.out" 2>&1
PAYER=$(b58 Public < "$DIR/payer.out"); PIK=$(ikey < "$DIR/payer.out")
[ -n "$FUNDER" ] && [ -n "$PAYER" ] && [ -n "$PIK" ] || { bad "wallets (funder '$FUNDER', payer '$PAYER')"; exit 1; }
FUND=${FUND:-2000000000}
vc "$DIR/funder" wallet auth-transfer send --from "Public/$FUNDER" --to-initial-key "$PIK" --amount "$FUND" > "$DIR/fund.out" 2>&1
pbal() { vc "$DIR/deployer" balance "$PAYER" 2>/dev/null | grep -oE '[0-9]+' | head -1; }
B0=$(pbal); [ "${B0:-0}" -gt 0 ] && ok "payer Public/$PAYER funded: $B0" || { bad "payer not funded"; cat "$DIR/fund.out"; exit 1; }

# 3. params (rehearsal, loopback) and this build's own ids pinned
read -r VI _ < <("$VESTING_CLI" image-id "$VESTING_ELF")
{ echo "# rehearsal: the ids of the ELFs given"; echo "vesting_image_id = $VI"; echo "vesting_elf_sha256 = $(shasum -a 256 "$VESTING_ELF" | cut -d' ' -f1)"
  if [ -n "${TOKEN_ELF:-}" ]; then read -r TI _ < <("$VESTING_CLI" image-id "$TOKEN_ELF"); echo "token_image_id = $TI"; echo "token_elf_sha256 = $(shasum -a 256 "$TOKEN_ELF" | cut -d' ' -f1)"; fi
} > "$DIR/expected-image-ids.txt"
cat > "$DIR/params.toml" <<EOF
[network]
name = "rehearsal"
rpc_url = "$RPC"
expected_channel_id = "$CHANNEL"
expected_zone_id = ""
lez_version = "0.4.1"
rehearsal = true
[accounts]
payer = "$PAYER"
[artifacts]
vesting_elf = "$VESTING_ELF"
token_elf = "${TOKEN_ELF:-}"
expected_image_ids_file = "$DIR/expected-image-ids.txt"
[tooling]
vesting_cli = "$VESTING_CLI"
state_file = "$DIR/state/deploy-state.env"
EOF
export LEE_WALLET_HOME_DIR=$DIR/deployer
K() { "$HERE/deploy.sh" --params "$DIR/params.toml" "$@"; }

# 4. dry run: sends nothing, makes no account
W0=$(shasum "$DIR/deployer/storage.json" | cut -d' ' -f1)
K > "$DIR/dry.log" 2>&1 && grep -q 'dry run, nothing sent' "$DIR/dry.log" \
  && [ "$(shasum "$DIR/deployer/storage.json" | cut -d' ' -f1)" = "$W0" ] && [ ! -s "$DIR/state/deploy-state.env" ] && [ "$(pbal)" = "$B0" ] \
  && ok "dry run: prints the plan, no account made, nothing sent" || { bad "dry run"; tail -20 "$DIR/dry.log"; }

# 5. the image gate: a wrong pinned id refuses before anything is sent
cp "$DIR/expected-image-ids.txt" "$DIR/good-ids.txt"
sed -i.bak "s/^vesting_image_id = .*/vesting_image_id = $(printf 'ab%.0s' $(seq 1 32))/" "$DIR/expected-image-ids.txt"
K --send > "$DIR/gate.log" 2>&1; rc=$?
cp "$DIR/good-ids.txt" "$DIR/expected-image-ids.txt"
[ $rc != 0 ] && grep -q 'refusing to send' "$DIR/gate.log" && [ ! -s "$DIR/state/deploy-state.env" ] && [ "$(pbal)" = "$B0" ] \
  && ok "image gate: a send with a wrong pinned id refuses, nothing sent" || { bad "image gate"; tail -10 "$DIR/gate.log"; }

# 6. the deploy, then a rerun that must skip everything
K --send > "$DIR/send.log" 2>&1 && grep -q 'deployed vesting' "$DIR/send.log" && grep -q 'image .* OK' "$DIR/send.log" \
  && ok "deploy.sh --send: deployed and read back" || { bad "deploy.sh --send"; tail -30 "$DIR/send.log"; exit 1; }
B1=$(pbal)
K --send > "$DIR/rerun.log" 2>&1 && grep -q 'vesting already deployed' "$DIR/rerun.log" && [ "$(pbal)" = "$B1" ] \
  && ok "rerun: resumes, skips the deployed program, spends nothing" || { bad "rerun"; tail -20 "$DIR/rerun.log"; }
. "$DIR/state/deployed-ids.env"
ok "spent on the deploy: $((B0 - B1)) (payer $B0 -> $B1)$([ -n "${TOKEN_ELF:-}" ] && echo ', vesting + token')"

# 7. smoke: a native schedule created by the payer and claimed by a new beneficiary
vc "$DIR/bene" wallet init --allow-empty-password > "$DIR/bene-init.out" 2>&1
vc "$DIR/bene" wallet account new public > "$DIR/bene.out" 2>&1
BENE=$(b58 Public < "$DIR/bene.out"); BIK=$(ikey < "$DIR/bene.out")
vc "$DIR/deployer" wallet auth-transfer send --from "Public/$PAYER" --to-initial-key "$BIK" --amount 20000000 > /dev/null 2>&1
NOW=$(( $(date +%s) * 1000 )); PG=(--program "$VEST_PROGRAM_ID")
vc "$DIR/deployer" "${PG[@]}" create --creator "$PAYER" --beneficiary "$BENE" --token 0000000000000000000000000000000000000000000000000000000000000000 \
  --total 1000000 --kind linear --start $((NOW - 60000)) --end $((NOW + 60000)) > "$DIR/create.log" 2>&1 \
  && SID=$(grep -oE 'created schedule [0-9]+' "$DIR/create.log" | awk '{print $3}') \
  && ADDR=$(vc "$DIR/deployer" "${PG[@]}" address "$SID" 2>/dev/null | grep -oE '[0-9a-f]{64}' | head -1) && [ -n "$ADDR" ] \
  && ok "smoke: native schedule created ($ADDR)" || { bad "smoke create"; tail -10 "$DIR/create.log"; }
BID=$(vc "$DIR/bene" "${PG[@]}" import "$ADDR" 2>/dev/null | grep -oE ' as [0-9]+' | awk '{print $2}')
vc "$DIR/bene" "${PG[@]}" claim "${BID:-0}" --yes > "$DIR/claim.log" 2>&1 && grep -qE '^claimed [1-9]' "$DIR/claim.log" \
  && ok "smoke: the beneficiary claimed ($(grep -E '^claimed' "$DIR/claim.log" | head -1))" || { bad "smoke claim"; tail -10 "$DIR/claim.log"; }

# 8. canonical token config read-back and rogue token refusal (when TOKEN_ELF was deployed)
if [ -n "${TOKEN_ELF:-}" ]; then
  vc "$DIR/deployer" "${PG[@]}" show-config > "$DIR/config.log" 2>&1 \
    && grep -q 'status: initialized' "$DIR/config.log" \
    && grep -q "$TOKEN_PROGRAM_ID" "$DIR/config.log" \
    && ok "config: show-config reports initialized canonical token program ($TOKEN_PROGRAM_ID)" \
    || { bad "show-config"; cat "$DIR/config.log"; }
  ROGUE_TP=$(vc "$DIR/deployer" deploy --elf "$TOKEN_ELF" --payer "$PAYER" 2>&1 | sed -n 's/^program //p' | head -1)
  ROGUE_DEF=$(vc "$DIR/deployer" --token-program "$ROGUE_TP" token-new --holder "$PAYER" --supply 1000000 2>&1 | sed -n 's/^definition //p' | head -1)
  if [ -n "$ROGUE_TP" ] && [ -n "$ROGUE_DEF" ]; then
    vc "$DIR/deployer" "${PG[@]}" --token-program "$ROGUE_TP" create --creator "$PAYER" --beneficiary "$BENE" --token "$ROGUE_DEF" \
      --total 1000 --kind linear --start $((NOW - 60000)) --end $((NOW + 60000)) > "$DIR/rogue.log" 2>&1
    rc=$?
    [ $rc != 0 ] && ok "config: rogue token program schedule refused" || { bad "rogue token accepted"; cat "$DIR/rogue.log"; }
  else
    bad "config: could not deploy rogue token program"
  fi
fi

echo "== $([ $fail = 0 ] && echo 'all passed' || echo 'FAILURES') in $(el); results $RES"
exit $fail
