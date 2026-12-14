#!/bin/bash
# Run LEZ v0.4.1's own indexer_service against the official LEZ v0.4.1 testnet and read Vest
# events back with getEvents. Read-only: it only reads a Logos Blockchain (Bedrock) node's HTTP
# API and sends no transactions.
#
#   ./run-indexer.sh config    write indexer_config.json
#   ./run-indexer.sh start     start the indexer in the background (pid in indexer.pid)
#   ./run-indexer.sh status    indexer getStatus + last finalized LEZ block + node LIB
#   ./run-indexer.sh wait N [DEADLINE]  block until the indexer has finalized LEZ block N, or until
#                              DEADLINE (unix seconds) passes; returns 2 on deadline, 3 on a stall
#   ./run-indexer.sh query [tx_list.tsv ...]  run getEvents for the Vest program and live txs
#                              (default: txs-ag79c-20261213.tsv + txs-ag79c-20261214.tsv) -> getevents-vest.log
#   ./run-indexer.sh stop      stop the indexer started here
#   ./run-indexer.sh all [N] [DEADLINE]  config + start + wait N (default 7869) + query + stop
#                              (query runs on the deadline too, so the log shows what was final)
#
# Environment (defaults in brackets):
#   DIR           working dir holding the binary, config, data, logs [the script's directory]
#   BIN           indexer_service binary [$DIR/indexer_service, else $DIR/target/release/indexer_service]
#   BEDROCK_ADDR  Bedrock node HTTP API [http://127.0.0.1:8081 = the M2 node when run on the M2]
#   PORT          indexer JSON-RPC port [8779]
#
# How it was run (2026-12-07): build.sh builds indexer_service from LEZ tag v0.4.1
#   (347821138182b9daf09b5a8472ef003d959f51b2) with --features prove, the upstream Dockerfile default
#   (in-process execution, no r0vm). It then ran next to a Logos Blockchain node (its HTTP API on
#   127.0.0.1:8081) with `./run-indexer.sh all 7869`. The indexer replays the LEZ channel from the
#   Bedrock genesis and serves only Bedrock-FINALIZED blocks; finality lagged the wall clock by ~7 h
#   that day. Its RPC listens on 0.0.0.0:$PORT, so firewall it or run it on a private host.
set -euo pipefail
DIR=${DIR:-$(cd "$(dirname "$0")" && pwd)}
BIN=${BIN:-$( [ -x "$DIR/indexer_service" ] && echo "$DIR/indexer_service" || echo "$DIR/target/release/indexer_service")}
BEDROCK_ADDR=${BEDROCK_ADDR:-http://127.0.0.1:8081}
PORT=${PORT:-8779}
URL=http://127.0.0.1:$PORT
CHANNEL=0404040404040404040404040404040404040404040404040404040404040404   # getChannelId on https://testnet.lez.logos.co
cd "$DIR"

rpc() { curl -s -m 30 "$URL" -H 'content-type: application/json' \
          -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"$1\",\"params\":${2:-[]}}"; }

cmd_config() {
  cat > indexer_config.json <<JSON
{
  "consensus_info_polling_interval": "5s",
  "bedrock_config": { "addr": "$BEDROCK_ADDR" },
  "channel_id": "$CHANNEL",
  "allow_chain_reset": false,
  "event_filter": "archival"
}
JSON
  cat indexer_config.json
}

cmd_start() {
  [ -f indexer_config.json ] || cmd_config
  if [ -f indexer.pid ] && kill -0 "$(cat indexer.pid)" 2>/dev/null; then echo "already running pid $(cat indexer.pid)"; return; fi
  curl -sf -m 10 "$BEDROCK_ADDR/cryptarchia/info" >/dev/null || { echo "Bedrock node $BEDROCK_ADDR not reachable"; exit 1; }
  mkdir -p data
  RUST_LOG=${RUST_LOG:-info,risc0_zkvm=warn,jsonrpsee_server=warn} \
    nohup nice -n 10 "$BIN" indexer_config.json --port "$PORT" --data-dir "$DIR/data" >> indexer.log 2>&1 &
  echo $! > indexer.pid
  echo "started indexer pid $(cat indexer.pid), log $DIR/indexer.log, rpc $URL"
}

cmd_status() {
  echo "getStatus: $(rpc getStatus)"
  echo "getLastFinalizedBlockId: $(rpc getLastFinalizedBlockId)"
  echo "node: $(curl -s -m 10 "$BEDROCK_ADDR/cryptarchia/info")"
}

cmd_wait() {
  local target=${1:-7869} deadline=${2:-0} last
  while :; do
    last=$(rpc getLastFinalizedBlockId | python3 -c 'import sys,json;r=json.load(sys.stdin).get("result");print(r if r is not None else 0)' 2>/dev/null || echo 0)
    echo "$(date -u +%FT%TZ) indexed LEZ block $last / $target"
    [ "$last" -ge "$target" ] && return 0
    st=$(rpc getStatus)
    case "$st" in *'"Stalled"'*|*'"stall_reason":{'*|*'"stall_reason":"'*) echo "indexer STALLED: $st"; return 3;; esac
    if [ "$deadline" -gt 0 ] && [ "$(date +%s)" -ge "$deadline" ]; then echo "deadline reached"; return 2; fi
    kill -0 "$(cat indexer.pid)" 2>/dev/null || { echo "indexer exited, see indexer.log"; tail -20 indexer.log; return 1; }
    sleep 60
  done
}

cmd_query() {
  if [ "$#" -gt 0 ]; then
    python3 "$DIR/query-vest-events.py" "$URL" "$@" | tee "$DIR/getevents-vest.log"
  else
    python3 "$DIR/query-vest-events.py" "$URL" \
      "$DIR/txs-ag79c-20261213.tsv" \
      "$DIR/txs-ag79c-20261214.tsv" | tee "$DIR/getevents-vest.log"
  fi
}

cmd_stop() {
  [ -f indexer.pid ] || { echo "no indexer.pid"; return; }
  kill "$(cat indexer.pid)" 2>/dev/null && echo "stopped pid $(cat indexer.pid)" || echo "not running"
  rm -f indexer.pid
}

case "${1:-}" in
  config) cmd_config ;;
  start) cmd_start ;;
  status) cmd_status ;;
  wait) cmd_wait "${2:-7869}" "${3:-0}" ;;
  query) shift; cmd_query "$@" ;;
  stop) cmd_stop ;;
  all) cmd_config; cmd_start; rc=0; cmd_wait "${2:-7869}" "${3:-0}" || rc=$?
       cmd_query || true; cmd_stop ;;
  *) sed -n 2,20p "$0"; exit 1 ;;
esac
