#!/usr/bin/env bash
# draw-job.sh <앞 SHA> <뒤 SHA>: 고치지 않은 견본에서 그림이 달라진 쪽마다 무엇이 얼마나 움직였는지,
# 한컴 PDF의 낱말 자리에 앞뒤 어느 쪽이 가까운지 적는다.
set -euo pipefail
. ./checkout.sh
i=0
for sha in "$1" "$2"; do i=$((i+1)); co "$sha"; probe "./probe-$i"
  [ $i = 1 ] && git -C "$work" -c core.quotePath=false ls-files samples | grep -iE '\.(hwp|hwpx)$' > list.txt
  echo "=== $sha $(wc -l < list.txt) $(date +%H:%M)"
  python3 -I many.py "$top/probe-$i" list.txt "$work" "open-$i.tsv" 900 open '{}'
done
python3 -I draw-cmp.py "$top/probe-1" "$top/probe-2" "$work" "${3:-10}"
echo "=== DRAW DONE"
git -C "$src" worktree remove -f "$work"
