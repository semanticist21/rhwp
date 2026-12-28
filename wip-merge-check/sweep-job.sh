#!/usr/bin/env bash
# sweep-job.sh <앞 SHA> <뒤 SHA> <몇 문서마다 하나>: 편집 여덟 가지를 견본에서 돌려 화면·저장·되돌리기를 견준다.
set -euo pipefail
. ./checkout.sh
i=0
for sha in "$1" "$2"; do i=$((i+1)); co "$sha"; probe "./probe-$i"
  [ $i = 1 ] && git -C "$work" -c core.quotePath=false ls-files samples | grep -iE '\.(hwp|hwpx)$' | awk -v n="$3" 'NR%n==0' > list.txt
  echo "=== $sha $(wc -l < list.txt) $(date +%H:%M)"
  python3 -I many.py "$top/probe-$i" list.txt "$work" "sweep-$i.tsv" 600 all '{}' 3
done
python3 -I many.py "$top/probe-2" list.txt "$work" sweep-3.tsv 600 all '{}' 3
echo "=== 비교 $(date +%H:%M)"
python3 -I sweep-cmp.py
echo "=== SWEEP DONE"
git -C "$src" worktree remove -f "$work"
