#!/usr/bin/env bash
# own.sh: 원격 wip/nested-cut이 이 작업 폴더의 HEAD 그대로이거나 그 조상일 때만 성공한다.
set -euo pipefail
W=/Users/kkomi/.cache/hannote-parity/sync-l566/nested-wt
g() { git -C "$W" -c gc.auto=0 -c maintenance.auto=false "$@"; }
r=$(g ls-remote https://github.com/semanticist21/rhwp.git refs/heads/wip/nested-cut | cut -f1)
[ -n "$r" ] || { echo "원격을 읽지 못함"; exit 1; }
if GIT_NO_LAZY_FETCH=1 g cat-file -e "$r^{commit}" 2>/dev/null && g merge-base --is-ancestor "$r" HEAD; then
  echo "내 가지 그대로: $r"
else
  echo "다른 세션이 이어받음: 원격 $r, 내 HEAD $(g rev-parse HEAD). 밀지 않는다."
  exit 1
fi
