#!/usr/bin/env bash
# multi-job.sh <SHA:패치:사례,사례>...: 여러 커밋에서 cases-job을 잇따라 돌린다.
for item in "$@"; do IFS=: read -r sha patch names <<< "$item"; echo "=== RUN $sha $patch $names"
  bash cases-job.sh "$sha" "$patch" ${names//,/ } 2>&1 | sed 's/^/    /' | grep -E "PAGES|^ *P1|test |panicked|assert|left|right|없음|error|WARN|RUN|DONE|TR |DOC |PAGE|LINE " ; done
echo "=== MULTI DONE"
