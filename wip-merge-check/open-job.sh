#!/usr/bin/env bash
# open-job.sh <앞 SHA> <뒤 SHA>: 고치지 않은 모든 견본의 쪽 글과 그림을 견주고 달라진 문서를 한컴 PDF에 댄다.
set -euo pipefail
. ./checkout.sh
which pdftotext pdfinfo || true
i=0
for sha in "$1" "$2"; do i=$((i+1)); co "$sha"; probe "./probe-$i"
  [ $i = 1 ] && git -C "$work" -c core.quotePath=false ls-files samples | grep -iE '\.(hwp|hwpx)$' > list.txt
  echo "=== $sha $(wc -l < list.txt) $(date +%H:%M)"
  python3 -I many.py "$top/probe-$i" list.txt "$work" "open-$i.tsv" 900 open '{}'
done
echo "=== 비교 $(date +%H:%M)"
python3 -I open-cmp.py "$top/probe-1" "$top/probe-2" "$work"
echo "=== OPEN DONE"
git -C "$src" worktree remove -f "$work"
