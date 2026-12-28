#!/usr/bin/env bash
# dm-sweep2-job.sh <옛 SHA> <devel SHA> <새 SHA>: 훑기에서 시간을 넘긴 문서를 찾아 편집마다 걸린 시간과 스택을 적고,
# 나빠진 편집의 화면과 다시 연 문서가 어디서 다른지 보인다.
set -euo pipefail
. ./checkout.sh
co "$1"; probe ./probe-1
git -C "$work" -c core.quotePath=false ls-files samples | grep -iE '\.(hwp|hwpx)$' | awk 'NR%10==0' > list.txt
co "$3"; probe ./probe-3
python3 -I many.py "$top/probe-3" list.txt "$work" slow.tsv 120 all '{}' 3
grep -P '\tTIMEOUT$' slow.tsv | cut -f1 > slow.txt || true
echo "=== 120초를 넘긴 문서"; cat slow.txt
# devel은 느린 문서가 있을 때만 만든다. 우리 병합만 느린지 가린다.
if [ -s slow.txt ]; then co "$2"; probe ./probe-2; co "$3"; fi
while read -r doc; do
  for op in insrow delrow inscol split cell enter type para; do
    for k in 1 2 3; do
      a=$(date +%s); timeout 90 "./probe-$k" "$op" "$work/$doc" 3 </dev/null >/dev/null 2>&1 && r=ok || r=$?
      echo "$doc $op probe-$k $r $(( $(date +%s) - a ))초"
      if [ "$k$r" = 3124 ] && command -v gdb >/dev/null; then
        ./probe-3 "$op" "$work/$doc" 3 </dev/null >/dev/null 2>&1 & pid=$!
        sleep 40; for _ in 1 2 3; do gdb -p $pid -batch -ex bt 2>/dev/null | grep '^#' | cut -c1-170 | head -40; echo --; sleep 5; done
        kill $pid || true; wait $pid 2>/dev/null || true
      fi
    done
  done
done < slow.txt
echo "=== 화면과 다시 연 문서"
cp dm-probe.rs.py ej_probe.rs.py; probe ./probe-4
while IFS='|' read -r doc op; do
  rm -rf out; mkdir out; echo "* $doc $op"
  ./probe-4 dump "$work/$doc" "$op" 3 out/x </dev/null || { echo 실패; continue; }
  for f in out/x-live-*.svg; do g=${f/live/again}; [ -f "$g" ] || { echo "$g 없음"; continue; }
    sed 's/></>\n</g' "$f" > f.txt; sed 's/></>\n</g' "$g" > g.txt
    cmp -s f.txt g.txt || { echo "  ${f##*-}"; diff f.txt g.txt | cut -c1-240 | head -14 || true; }; done
done < dm-edits.txt
echo "=== 편집 뒤 쪽 수가 다른 문서에서 글이 처음 갈리는 쪽"
tail -5 dm-edits.txt | while IFS='|' read -r doc op; do
  for p in $(seq 0 70); do
    for k in 1 3; do ./probe-$k svg "$work/$doc" "$op" $p </dev/null 2>/dev/null | sed 's/<[^>]*>//g' | tr -d ' \n' > "t$k" || true; done
    cmp -s t1 t3 || { echo "* $doc $op $((p+1))쪽"; tail -c 240 t1; echo; tail -c 240 t3; echo; break; }
  done
done
echo "=== SWEEP2 DONE"
