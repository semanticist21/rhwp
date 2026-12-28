#!/usr/bin/env bash
# order-job.sh <SHA>: 같은 줄 넣기를 여러 번 돌려 달라지는 그림 줄을 보인다.
set -euo pipefail
. ./checkout.sh
co "$1"; probe ./probe
for f in samples/issue6882/synth_cell_enter_table_growth.hwp tests/fixtures/pr7491_edited_indent/growth-8.hwp; do
  for p in 0 1 2; do
    for i in $(seq 1 24); do ./probe svg "$work/$f" insrow $p > "o-$i.svg" 2>/dev/null || true; done
    echo "== $f $p $(sha256sum o-*.svg | cut -c1-12 | sort | uniq -c | tr '\n' ' ')"
    for i in $(seq 2 24); do cmp -s o-1.svg "o-$i.svg" || { diff o-1.svg "o-$i.svg" | cut -c1-260 | head -12 || true; break; }; done
  done
done
git -C "$src" worktree remove -f "$work"
