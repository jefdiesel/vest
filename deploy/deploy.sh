#!/bin/bash
# Deploys the Vest program (and, if [artifacts].token_elf is set, the LEZ 0.4 token program built
# from vendor/lez-programs-token) on a LEZ v0.4.1 chain. Resumable: every account is kept in the
# state file the moment it exists, and each step reads the chain before it sends, so a rerun picks
# up where it stopped and never deploys twice.
#
#   deploy/deploy.sh --params FILE [--send] [STEP ...]
#
# STEP: accounts deploy-vesting deploy-token init-config verify (default: all, in that order). Without --send
# nothing is sent and no account is made: each step prints the command it would run (dry run).
#
# A send refuses unless: the chain answers with the pinned channel, zone and LEZ version; each ELF's
# image id and sha256 are the ones in [artifacts].expected_image_ids_file (the reproducible Docker
# build); and, for a non-loopback RPC, [network].rehearsal is false and expected_channel_id is set.
#
# Keys: none in the params file (lib.py refuses key-like fields) or in any log. The deployer wallet
# is the folder in LEE_WALLET_HOME_DIR; its password is read from the file LEE_WALLET_PASSWORD_FILE
# (mode 600) into the environment, never printed. The wallet ends up holding the payer, each program
# header (= the program id, and its UPGRADE key: back the folder up) and the segment accounts.
#
# Env: VESTING_CLI, VESTING_ELF, TOKEN_ELF override [tooling]/[artifacts].
set -euo pipefail
umask 077
HERE=$(cd "$(dirname "$0")" && pwd)
PY=${PY:-python3}
LIB="$PY $HERE/lib.py"

PARAMS=""; SEND=0; STEPS=()
while [ $# -gt 0 ]; do
  case $1 in
    --params) PARAMS=$2; shift 2 ;;
    --send) SEND=1; shift ;;
    -h|--help) sed -n '2,22p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    accounts|deploy-vesting|deploy-token|init-config|verify) STEPS+=("$1"); shift ;;
    *) echo "unknown argument: $1 (see --help)" >&2; exit 2 ;;
  esac
done
[ -n "$PARAMS" ] || { echo "--params FILE is required" >&2; exit 2; }
[ ${#STEPS[@]} -gt 0 ] || STEPS=(accounts deploy-vesting deploy-token init-config verify)

say() { printf '\n== %s\n' "$*"; }
info() { printf '   %s\n' "$*"; }
die() { printf 'STOP: %s\n' "$*" >&2; exit 1; }
id_of() { grep -oE "Public/[1-9A-HJ-NP-Za-km-z]{32,44}" | head -1 | cut -d/ -f2; }

# ---- params -------------------------------------------------------------------------------
P=$($LIB params "$PARAMS") || { echo "$P"; die "params check failed ($PARAMS)"; }
p() { echo "$P" | $PY -c "import json,sys; d=json.load(sys.stdin); v=$1; print('' if v is None else v)"; }
rel() { case $1 in /*|"") echo "$1" ;; *) echo "$(cd "$(dirname "$PARAMS")" && pwd)/$1" ;; esac; }
NET=$(p 'd.get("network",{}).get("name","net")')
RPC=$(p 'd.get("network",{}).get("rpc_url","")')
CHANNEL=$(p 'd.get("network",{}).get("expected_channel_id","")')
ZONE_PIN=$(p 'd.get("network",{}).get("expected_zone_id","")')
LEZ_VERSION=$(p 'd.get("network",{}).get("lez_version","")')
REHEARSAL=$(p 'd.get("network",{}).get("rehearsal",False)')
PAYER=$(p 'd.get("accounts",{}).get("payer","")')
VESTING_CLI=${VESTING_CLI:-$(rel "$(p 'd.get("tooling",{}).get("vesting_cli","")')")}
VESTING_ELF=${VESTING_ELF:-$(rel "$(p 'd.get("artifacts",{}).get("vesting_elf","")')")}
TOKEN_ELF=${TOKEN_ELF:-$(rel "$(p 'd.get("artifacts",{}).get("token_elf","")')")}
EXP=$(rel "$(p 'd.get("artifacts",{}).get("expected_image_ids_file","expected-image-ids.txt")')")
STATE=$(rel "$(p 'd.get("tooling",{}).get("state_file","state/deploy-state.env")')")
CFG_TOKEN_PROGRAM=${TOKEN_PROGRAM_ID:-$(p 'd.get("config",{}).get("token_program","")')}
[ -n "$RPC" ] || die "[network].rpc_url is empty"
[ -n "${LEE_WALLET_HOME_DIR:-}" ] || die "set LEE_WALLET_HOME_DIR to the deployer wallet folder"
if [ -n "${LEE_WALLET_PASSWORD_FILE:-}" ]; then
  [ -f "$LEE_WALLET_PASSWORD_FILE" ] || die "no password file at LEE_WALLET_PASSWORD_FILE"
  case $(stat -f %Lp "$LEE_WALLET_PASSWORD_FILE" 2>/dev/null || stat -c %a "$LEE_WALLET_PASSWORD_FILE") in
    600|400) ;; *) die "the password file must be mode 600" ;; esac
  LEE_WALLET_PASSWORD=$(cat "$LEE_WALLET_PASSWORD_FILE"); export LEE_WALLET_PASSWORD
fi
[ -x "$VESTING_CLI" ] || die "not executable: $VESTING_CLI (the vesting CLI, built with --features lez)"
[ -f "$VESTING_ELF" ] || die "no vesting guest ELF at $VESTING_ELF"
[ -z "$TOKEN_ELF" ] || [ -f "$TOKEN_ELF" ] || die "no token guest ELF at $TOKEN_ELF"
LOOPBACK=0; case $RPC in http://127.0.0.1:*|http://localhost:*|http://\[::1\]:*) LOOPBACK=1 ;; esac
if [ $SEND = 1 ] && [ "$REHEARSAL" = True ] && [ $LOOPBACK = 0 ]; then die "a rehearsal sends only to a loopback RPC, not $RPC"; fi
if [ $SEND = 1 ] && [ $LOOPBACK = 0 ] && [ -z "$CHANNEL" ]; then die "[network].expected_channel_id is empty: pin it before a live send"; fi

mkdir -p "$(dirname "$STATE")"; touch "$STATE"; chmod 600 "$STATE"
# shellcheck source=/dev/null
. "$STATE"
save() { grep -v "^$1=" "$STATE" > "$STATE.new" 2>/dev/null || true; echo "$1=$2" >> "$STATE.new"; mv "$STATE.new" "$STATE"; printf -v "$1" '%s' "$2"; }

WORK=$(dirname "$STATE")
V() { "$VESTING_CLI" --network "$RPC" --wallet "$LEE_WALLET_HOME_DIR" ${ZONE:+--zone-id "$ZONE"} \
        --state "$WORK/vesting-state.json" --lez-map "$WORK/vesting-lez-ids.json" --names "$WORK/vesting-names.json" "$@"; }
run() { # print, and send only with --send
  info "\$ vesting $*"
  [ $SEND = 1 ] || return 0
  V "$@" 2>&1 | grep -vE '^(Stored|Transaction data)' | cut -c1-240
  return "${PIPESTATUS[0]}"
}
balance() { V balance "$1" 2>/dev/null | grep -oE '[0-9]+' | head -1; }

# ---- preflight ----------------------------------------------------------------------------
say "preflight: $NET at $RPC ($([ "$REHEARSAL" = True ] && echo rehearsal || echo LIVE)$([ $SEND = 1 ] && echo ', sending' || echo ', dry run: nothing is sent'))"
NC=$($LIB network-check "$RPC" "$CHANNEL" "$ZONE_PIN" "$LEZ_VERSION") || {
  echo "$NC" | $PY -c 'import json,sys; [print("   network:", e) for e in json.load(sys.stdin)["errors"]]' 2>/dev/null || echo "$NC"
  die "the chain at $RPC is not the one in $PARAMS"; }
nc() { echo "$NC" | $PY -c "import json,sys; print(json.load(sys.stdin)['$1'])"; }
ZONE=$(nc zone_id); CHAIN_CHANNEL=$(nc channel_id); CHAIN_VERSION=$(nc lez_version)
BUILD_VERSION=$($PY -c 'import json,sys; print(json.load(open(sys.argv[1]))["build"])' "$HERE/../networks/lez-versions.json")
info "LEZ $CHAIN_VERSION, channel $CHAIN_CHANNEL, zone $ZONE, height $(curl -sf -m 15 -X POST "$RPC" -H 'Content-Type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getLastBlockId","params":[]}' | $PY -c 'import json,sys; print(json.load(sys.stdin)["result"])')"
[ "$CHAIN_VERSION" = "$BUILD_VERSION" ] || die "the chain runs LEZ $CHAIN_VERSION; this build is for $BUILD_VERSION (networks/lez-versions.json)"

read -r VEST_IMAGE VEST_SEGS _ < <("$VESTING_CLI" image-id "$VESTING_ELF")
info "vesting guest $VESTING_ELF: image $VEST_IMAGE, $VEST_SEGS segment(s), sha256 $(shasum -a 256 "$VESTING_ELF" | cut -d' ' -f1)"
TOKEN_IMAGE=""; TOKEN_SEGS=0
if [ -n "$TOKEN_ELF" ]; then
  read -r TOKEN_IMAGE TOKEN_SEGS _ < <("$VESTING_CLI" image-id "$TOKEN_ELF")
  info "token guest   $TOKEN_ELF: image $TOKEN_IMAGE, $TOKEN_SEGS segment(s), sha256 $(shasum -a 256 "$TOKEN_ELF" | cut -d' ' -f1)"
fi
# The image gate: the ELFs must be the reproducible build's (ids and sha256).
if [ -f "$EXP" ]; then
  G=$($LIB check-images "$EXP" "$VESTING_ELF" "$VEST_IMAGE" "$TOKEN_ELF" "$TOKEN_IMAGE") && info "image gate: the ELFs match $EXP" || {
    echo "$G" | $PY -c 'import json,sys; [print("   image gate:", e) for e in json.load(sys.stdin)["errors"]]'
    [ $SEND = 1 ] && die "the guest ELFs are not the ones in $EXP: refusing to send"
    info "WARNING: the ELFs do not match $EXP (a send would refuse)"; }
else
  [ $SEND = 1 ] && die "no $EXP: pin the reproducible build's image ids first"
  info "WARNING: no $EXP yet (a send would refuse)"
fi
[ -n "$PAYER" ] || die "[accounts].payer is empty"
info "payer Public/$PAYER balance $(balance "$PAYER" || echo '?')"

# ---- steps --------------------------------------------------------------------------------
new_account() { # VAR: make a public account in the deployer wallet once, keep it in the state file
  local var=$1 id
  [ -n "${!var:-}" ] && return 0
  if [ $SEND = 0 ]; then info "would make a public account for $var"; return 0; fi
  id=$(V wallet account new public 2>&1 | id_of)
  [ -n "$id" ] || die "could not make $var"
  save "$var" "$id"; info "$var = Public/$id"
}

step_accounts() {
  say "1. accounts in the deployer wallet (kept in $STATE)"
  local i
  new_account VEST_HEADER
  for i in $(seq 1 "$VEST_SEGS"); do new_account "VEST_SEG$i"; done
  if [ -n "$TOKEN_ELF" ]; then
    new_account TOKEN_HEADER
    for i in $(seq 1 "$TOKEN_SEGS"); do new_account "TOKEN_SEG$i"; done
  fi
  info "vesting program id (= its header, upgrade key): Public/${VEST_HEADER:-<new>} ($VEST_SEGS segments)"
  [ -z "$TOKEN_ELF" ] || info "token program id (= its header, upgrade key):   Public/${TOKEN_HEADER:-<new>} ($TOKEN_SEGS segments)"
}

deploy_one() { # LABEL ELF HEADER SEG_PREFIX COUNT WANT_IMAGE
  local label=$1 elf=$2 header=$3 pre=$4 n=$5 want=$6 have segs=() i v
  have=$($LIB header-image "$RPC" "$header" 2>/dev/null || true)
  if [ -n "$have" ]; then
    [ "$have" = "$want" ] || die "$label header Public/$header holds image $have, not $want"
    info "$label already deployed at Public/$header (image $have)"; return 0
  fi
  for i in $(seq 1 "$n"); do v=$pre$i; segs+=("Public/${!v:-<seg$i>}"); done
  # Updatable on testnet: no --immutable; the header key in this wallet can `program-loader update`.
  run wallet program-loader deploy --elf "$elf" --header "Public/$header" --segments "${segs[@]}" --payer "Public/$PAYER" || die "$label deploy failed"
  [ $SEND = 1 ] || return 0
  have=$($LIB header-image "$RPC" "$header" 2>/dev/null || true)
  [ "$have" = "$want" ] || die "$label header holds '$have' after the deploy, expected $want (rerun: it resumes)"
  info "deployed $label: Public/$header, image $have"
}
step_deploy_vesting() { say "2. deploy the vesting program"; deploy_one vesting "$VESTING_ELF" "${VEST_HEADER:-<vesting-header>}" VEST_SEG "$VEST_SEGS" "$VEST_IMAGE"; }
step_deploy_token() {
  [ -n "$TOKEN_ELF" ] || { say "3. token program: none ([artifacts].token_elf is empty)"; return 0; }
  say "3. deploy the token program"; deploy_one token "$TOKEN_ELF" "${TOKEN_HEADER:-<token-header>}" TOKEN_SEG "$TOKEN_SEGS" "$TOKEN_IMAGE"
}

step_init_config() {
  local want_tp=${CFG_TOKEN_PROGRAM:-${TOKEN_HEADER:-}}
  if [ -z "$want_tp" ] && [ -n "$TOKEN_ELF" ]; then
    want_tp="<token-header>"
  fi
  if [ -z "$want_tp" ]; then
    say "4. init-config: skipped (neither [config].token_program nor [artifacts].token_elf is set)"
    return 0
  fi
  say "4. initialize canonical token program config PDA (write-once)"
  local want_b58=$want_tp
  if [ "$want_tp" != "<token-header>" ]; then
    want_b58=$($PY -c "import sys; sys.path.insert(0, '$HERE'); import lib; print(lib.b58encode(lib.account(sys.argv[1])))" "$want_tp") || die "bad token_program: $want_tp"
  fi
  local have=""
  if [ -n "${VEST_HEADER:-}" ]; then
    have=$($LIB config-token "$RPC" "$VEST_HEADER" 2>/dev/null || true)
  fi
  if [ -n "$have" ]; then
    [ "$have" = "$want_b58" ] || die "config PDA already initialized to $have, not $want_b58"
    info "config already initialized to $have"
    save CANONICAL_TOKEN_PROGRAM "$have"
    return 0
  fi
  # LEZ v0.4.1 charges a public transaction's fee to its signer: InitConfig is signed by the program
  # account itself, so fund it first (about 1M LEZ; the fee reserve seen was 412,520).
  run wallet auth-transfer send --from "Public/${PAYER#Public/}" --to "Public/${VEST_HEADER:-<vesting-header>}" --amount 1000000 || die "funding the program account failed"
  run --program "${VEST_HEADER:-<vesting-header>}" --token-program "$want_b58" init-config || die "init-config failed"
  [ $SEND = 1 ] || return 0
  have=$($LIB config-token "$RPC" "$VEST_HEADER" 2>/dev/null || true)
  [ "$have" = "$want_b58" ] || die "config PDA holds '$have' after init-config, expected $want_b58 (rerun: it resumes)"
  save CANONICAL_TOKEN_PROGRAM "$have"
  info "initialized config PDA: canonical token program $have"
}

step_verify() {
  say "5. read back"
  [ $SEND = 1 ] || { info "(dry run: nothing to read back)"; return 0; }
  local hv ht="" hc="" want_tp=${CFG_TOKEN_PROGRAM:-${TOKEN_HEADER:-}}; hv=$($LIB header-image "$RPC" "$VEST_HEADER" || true)
  info "vesting Public/$VEST_HEADER image $hv $([ "$hv" = "$VEST_IMAGE" ] && echo OK || echo MISMATCH)"
  [ "$hv" = "$VEST_IMAGE" ] || die "vesting image mismatch"
  if [ -n "$TOKEN_ELF" ]; then
    ht=$($LIB header-image "$RPC" "$TOKEN_HEADER" || true)
    info "token   Public/$TOKEN_HEADER image $ht $([ "$ht" = "$TOKEN_IMAGE" ] && echo OK || echo MISMATCH)"
    [ "$ht" = "$TOKEN_IMAGE" ] || die "token image mismatch"
  fi
  if [ -n "$want_tp" ]; then
    local want_b58
    want_b58=$($PY -c "import sys; sys.path.insert(0, '$HERE'); import lib; print(lib.b58encode(lib.account(sys.argv[1])))" "$want_tp")
    hc=$($LIB config-token "$RPC" "$VEST_HEADER" || true)
    info "config  canonical token $hc $([ "$hc" = "$want_b58" ] && echo OK || echo MISMATCH)"
    [ "$hc" = "$want_b58" ] || die "config PDA token_program mismatch (got '$hc', expected '$want_b58')"
  fi
  local out="$WORK/deployed-ids.env"
  { echo "# $NET, written by deploy.sh $(date -u '+%F %T') UTC. Public ids only."
    echo "VEST_PROGRAM_ID=$VEST_HEADER"; echo "VEST_IMAGE_ID=$VEST_IMAGE"
    [ -z "$TOKEN_ELF" ] || { echo "TOKEN_PROGRAM_ID=$TOKEN_HEADER"; echo "TOKEN_IMAGE_ID=$TOKEN_IMAGE"; }
    [ -z "$hc" ] || echo "CANONICAL_TOKEN_PROGRAM=$hc"
    echo "LEZ_RPC_URL=$RPC"; echo "LEZ_CHANNEL_ID=$CHAIN_CHANNEL"; echo "LEZ_ZONE_ID=$ZONE"
  } > "$out"
  chmod 644 "$out"; info "wrote $out"; sed 's/^/   /' "$out"
  $LIB write-profile "$WORK/network.json" "$NET" "$RPC" "$CHAIN_VERSION" "$CHAIN_CHANNEL" "$ZONE" "$VEST_HEADER" "${hc:-${TOKEN_HEADER:-}}" >/dev/null
  chmod 644 "$WORK/network.json"; info "wrote $WORK/network.json (program ids for networks/*.json)"
}

for s in "${STEPS[@]}"; do
  case $s in
    accounts) step_accounts ;; deploy-vesting) step_deploy_vesting ;; deploy-token) step_deploy_token ;; init-config) step_init_config ;; verify) step_verify ;;
  esac
done
say "done ($([ $SEND = 1 ] && echo sent || echo 'dry run, nothing sent'))"
