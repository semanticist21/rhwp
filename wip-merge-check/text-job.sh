#!/usr/bin/env bash
# text-job.sh <찾을 글> <문서> <SHA[:패치]>...: 커밋마다 그 문서에서 찾을 글이 든 줄과 앞뒤 두 줄을 보인다.
set -euo pipefail
. ./checkout.sh
want=$1 doc=$2; shift 2
for item in "$@"; do sha=${item%%:*}; co "$sha"
  if [ "$item" != "$sha" ]; then git -C "$work" apply "$top/${item#*:}"; python3 -I ej_probe.rs.py "$work"; (cd "$work" && cargo build -q --release -p rhwp --example ej_probe); cp "$CARGO_TARGET_DIR/release/examples/ej_probe" ./p1
  else probe ./p1; fi
  echo "=== $item"; ./p1 text "$work/$doc" | tr '\f' '\n' | grep -n -A2 -B2 -- "$want" || true
done
echo "=== TEXT DONE"
