#!/usr/bin/env bash
# svg-diff-job.sh <앞 SHA> <뒤 SHA> <줄 수> <문서:쪽>...: 두 엔진이 그린 쪽 SVG의 차이를 보인다.
set -euo pipefail
. ./checkout.sh
i=0; for sha in "$1" "$2"; do i=$((i+1)); co "$sha"; probe "./probe-$i"; done
n=$3; shift 3
for item in "$@"; do doc=${item%:*} page=${item##*:}
  for i in 1 2; do ./probe-$i pages "$work/$doc" "./v$i" "$page"; sed 's/></>\n</g' "v$i-$page.svg" > "v$i.txt"; done
  echo "=== $item"; diff v1.txt v2.txt | cut -c1-330 | head -"$n" || true
done
echo "=== SVGDIFF DONE"
