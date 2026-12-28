#!/usr/bin/env bash
# dm-look.sh <목록 파일> <SHA>...: 목록(문서|쪽)의 쪽 SVG를 엔진마다 만들어 base64 tar로 출력한다.
set -euo pipefail
. ./checkout.sh
list=$1; shift; mkdir -p dm-out
i=0; for sha in "$@"; do i=$((i+1)); co "$sha"; probe "./probe-$i"; done
n=0; while IFS='|' read -r doc page _; do n=$((n+1))
  for k in $(seq 1 $i); do ./probe-$k pages "$work/$doc" "dm-out/$n-$k" "$page" </dev/null || echo "실패 $doc $page $k"; done
done < "$list"
echo "=== TAR"; tar cf - dm-out | xz -9e | base64 -w 4000; echo "=== TAREND"
