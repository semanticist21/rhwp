#!/usr/bin/env bash
# away-job.sh <SHA>...: away.txt(문서|쪽|한컴 PDF)의 쪽마다 엔진별 낱말 자리를 한컴 PDF와 견준다.
set -euo pipefail
. ./checkout.sh
i=0; for sha in "$@"; do i=$((i+1)); co "$sha"; probe "./probe-$i"; done
echo "=== 엔진 $*"
while IFS='|' read -r doc page pdf; do
  v=(); for k in $(seq 1 $i); do ./probe-$k pages "$work/$doc" "./v$k" "$page" </dev/null; v+=("v$k-$page.svg"); done
  echo "* $doc $page쪽"; python3 -I draw-cmp.py --spots "$work" "$work/$pdf" "$page" "${v[@]}" || echo "   실패"
done < away.txt
echo "=== AWAY DONE"
