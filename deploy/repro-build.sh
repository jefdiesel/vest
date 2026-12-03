#!/usr/bin/env bash
# Reproducible guest builds of Vest's two guests (vesting_guest, token_guest), each built inside
# RISC Zero's digest-pinned Docker builder (the recipe of logos-names deploy/repro-build.sh).
#
#   deploy/repro-build.sh --out DIR [--jobs N]
#
# Writes to --out:
#   expected-image-ids.txt   vesting_image_id / token_image_id / *_elf_sha256 (deploy.sh's format)
#   vesting_guest.bin, token_guest.bin, SHA256SUMS
# Needs: docker (linux/amd64), cargo with the repo's rust-toolchain, rzup with RISC Zero Rust
# 1.97.0 (risc0-build asks for it even when it builds in Docker). Guests compile in the builder.
set -euo pipefail
BUILDER_IMAGE=risczero/risc0-guest-builder
BUILDER_TAG=r0.1.97.0
BUILDER_DIGEST=sha256:7ae0a27fa72b10fb5c1066005bd949ae43dc4ead8a284f2d6572b99c82ab4468
ROOT=$(cd "$(dirname "$0")/.." && pwd -P)
OUT=""; JOBS=${CARGO_BUILD_JOBS:-4}
while [ $# -gt 0 ]; do
  case $1 in --out) OUT=$2; shift 2 ;; --jobs) JOBS=$2; shift 2 ;;
    *) echo "unknown argument $1" >&2; exit 2 ;; esac
done
[ -n "$OUT" ] || { echo "usage: $0 --out DIR [--jobs N]" >&2; exit 2; }
mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd -P)
for b in docker cargo python3 sha256sum; do command -v $b >/dev/null || { echo "need $b" >&2; exit 2; }; done
[[ "$(rzup show 2>/dev/null)" == *1.97.0* ]] || { echo "need rzup with RISC Zero Rust 1.97.0 (rzup install rust 1.97.0)" >&2; exit 2; }

ref="$BUILDER_IMAGE@$BUILDER_DIGEST"
docker pull "$ref" >&2
docker image inspect --format='{{json .RepoDigests}}' "$ref" | grep -q "$ref" || { echo "builder digest mismatch" >&2; exit 1; }
docker tag "$ref" "$BUILDER_IMAGE:$BUILDER_TAG"
TAG="$BUILDER_TAG@$BUILDER_DIGEST"   # risc0-build writes FROM <image>:<tag>@<digest>: Docker refuses any other image

log=$(mktemp)
echo "== building vesting_guest and token_guest in Docker (-p vesting-methods)" >&2
( cd "$ROOT" && RISC0_USE_DOCKER=1 RISC0_DOCKER_CONTAINER_TAG="$TAG" \
    cargo check --release --locked -j "$JOBS" -p vesting-methods --message-format=json > "$log" )
python3 -I - "$log" "$OUT" <<'PY'
import json, os, re, shutil, struct, sys
log, out = sys.argv[1:3]
dirs = []
for line in open(log):
    if not line.startswith("{"): continue
    m = json.loads(line)
    if m.get("reason") == "build-script-executed" and "vesting-methods" in m.get("package_id", "") \
            and os.path.isfile(os.path.join(m["out_dir"], "methods.rs")):
        dirs.append(m["out_dir"])
assert dirs, "no methods.rs for vesting-methods"
text = open(os.path.join(dirs[-1], "methods.rs")).read()
for const, name in (("VESTING_GUEST", "vesting_guest"), ("TOKEN_GUEST", "token_guest")):
    words = re.search(const + r"_ID\s*:\s*\[u32\s*;\s*8\]\s*=\s*\[([^\]]+)\]", text, re.S).group(1)
    ws = [int(re.sub(r"_?u32$", "", w.strip()).replace("_", ""), 0) for w in words.split(",") if w.strip()]
    assert len(ws) == 8
    path = re.search(const + r'_PATH\s*:\s*&str\s*=\s*"([^"]+)"', text).group(1)
    shutil.copyfile(path, os.path.join(out, name + ".bin"))
    open(os.path.join(out, name + ".id"), "w").write(b"".join(struct.pack("<I", w) for w in ws).hex() + "\n")
PY
rm -f "$log"
( cd "$OUT" && sha256sum vesting_guest.bin token_guest.bin > SHA256SUMS )
{ echo "# Reproducible (Docker) guest builds: $BUILDER_IMAGE:$TAG"
  echo "# vest $(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo '?') methods/{vesting_guest,token_guest}"
  echo "vesting_image_id = $(cat "$OUT/vesting_guest.id")"
  echo "token_image_id = $(cat "$OUT/token_guest.id")"
  echo "vesting_elf_sha256 = $(sha256sum "$OUT/vesting_guest.bin" | cut -d' ' -f1)"
  echo "token_elf_sha256 = $(sha256sum "$OUT/token_guest.bin" | cut -d' ' -f1)"
} > "$OUT/expected-image-ids.txt"
rm -f "$OUT"/*.id
cat "$OUT/expected-image-ids.txt"
