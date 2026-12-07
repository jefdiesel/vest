#!/bin/bash
# Build LEZ v0.4.1 indexer_service (release, feature prove = in-process execution, as in the
# upstream Dockerfile). SRC = a checkout of logos-co/logos-execution-zone at tag v0.4.1.
set -euo pipefail
SRC=${SRC:?set SRC to a logos-execution-zone checkout at v0.4.1}
export RISC0_SKIP_BUILD=1
cd "$SRC"
git rev-parse HEAD   # expect 347821138182b9daf09b5a8472ef003d959f51b2
nice -n 10 cargo build --release -p indexer_service --features prove --bin indexer_service
ls -la "${CARGO_TARGET_DIR:-target}/release/indexer_service"
