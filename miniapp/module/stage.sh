#!/bin/bash
# stage.sh <out-dir>: standalone buildable copies of the two Basecamp packages, from this checkout.
#   <out>/module  the `vesting` core module: flake + rust-lib/, with the repository crates it
#                 uses copied into rust-lib/vest/ (the builder compiles only rust-lib/)
#   <out>/app     the `vesting_ui` mini-app (QML), whose `vesting` input is <out>/module
#
# Inside a git checkout both packages also build directly without staging:
#   (cd miniapp/module && nix build .#lgx-portable)
#   (cd miniapp && nix build .#lgx-portable)
#
# From a staged copy (e.g. synced to a build host without git; see docs/BASECAMP-TEST.md):
#   (cd <out>/module && nix build .#lgx-portable)
#   (cd <out>/app && nix build .#lgx-portable --override-input vesting path:<out>/module)
set -euo pipefail
R=$(cd "$(dirname "$0")/../.." && pwd)
O=${1:?give an output folder}
case "$O" in /*) ;; *) O="$PWD/$O" ;; esac
rm -rf "$O"; mkdir -p "$O/module/rust-lib/vest/miniapp/module" "$O/app"
X=(--exclude target --exclude 'result*' --exclude generated --exclude vest --exclude logos-rust-sdk-src)
rsync -a "${X[@]}" "$R/miniapp/module/" "$O/module/" --exclude core --exclude stage.sh
for d in core sdk program vendor networks; do rsync -a "${X[@]}" "$R/$d" "$O/module/rust-lib/vest/"; done
rsync -a "${X[@]}" "$R/miniapp/module/core" "$O/module/rust-lib/vest/miniapp/module/"
rsync -a "${X[@]}" "$R/miniapp/" "$O/app/" --exclude module --exclude tools --exclude '*.test.mjs' --exclude README.md
# Point the staged copies' relative flake inputs at the staged layout so builds outside git
# do not escape <out>/module (vest-repo is already populated in rust-lib/vest/).
sed 's|url = "path:\.\./\.\.";|url = "path:./rust-lib/vest";|' "$O/module/flake.nix" > "$O/module/flake.nix.tmp"
mv "$O/module/flake.nix.tmp" "$O/module/flake.nix"
sed 's|vesting\.url = "path:\./module";|vesting.url = "path:../module";|' "$O/app/flake.nix" > "$O/app/flake.nix.tmp"
mv "$O/app/flake.nix.tmp" "$O/app/flake.nix"
echo "staged in $O"
