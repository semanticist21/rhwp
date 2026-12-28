#!/usr/bin/env bash
# page-job.sh <앞 SHA> <뒤 SHA>: 고치지 않은 견본 문서의 모든 쪽 SVG가 두 엔진에서 같은지 본다.
set -euo pipefail
top=$(pwd); src=$top/engine/rhwp; work=$top/rhwp-pages
if [ ! -d "$src/.git" ]; then
  mkdir -p engine
  git clone --filter=blob:none --no-checkout https://github.com/semanticist21/rhwp.git "$src"
fi
export CARGO_TARGET_DIR=$top/target
i=0
for sha in "$1" "$2"; do
  i=$((i+1))
  git -C "$src" fetch -q origin "$sha"
missing="$(mktemp -d)"
GIT_NO_LAZY_FETCH=1 git -C "$src" rev-list --objects --missing=print --max-count=1 "$sha" | sed -n 's/^?//p' | split -l 3000 - "$missing/"
for part in "$missing"/*; do
  [ -e "$part" ] || break
  echo "받는 중: $(basename "$part")"
  for try in 1 2 3; do
    git -C "$src" -c fetch.negotiationAlgorithm=noop fetch -q origin --no-tags --no-write-fetch-head --recurse-submodules=no --filter=blob:none --stdin < "$part" && break
    [ "$try" -lt 3 ] || exit 1
  done
done
rm -rf "$missing"
  git -C "$src" worktree prune; rm -rf "$work"
  git -C "$src" worktree add -q -f --detach "$work" "$sha"
  [ $i = 1 ] || (cd "$work" && git apply "$top/b8-src.patch")
  export RUSTUP_TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$work/rust-toolchain.toml")
  [ $i = 1 ] && git -C "$work" -c core.quotePath=false ls-files samples | grep -iE '\.(hwp|hwpx)$' > list.txt
  echo "=== $sha 문서 $(wc -l < list.txt) $(date +%H:%M)"
  (cd "$work" && cargo build -q --locked --release -p rhwp --bin rhwp)
  cp "$CARGO_TARGET_DIR/release/rhwp" "rhwp-$i"
  python3 -I pages.py "$top/rhwp-$i" list.txt "$work" "pages-$i.tsv"
done
cmp "rhwp-1" "rhwp-2" && { echo "두 실행 파일이 같다: 비교가 잘못됐다"; exit 1; }
python3 -I - <<'PY'
import collections
def load(n): return {l.split("\t")[0]: l.rstrip("\n").split("\t")[1:] for l in open(n)}
a,b=load("pages-1.tsv"),load("pages-2.tsv")
print("종료 코드", collections.Counter(v[0] for v in a.values()), collections.Counter(v[0] for v in b.values()))
print("쪽", sum(len(v)-1 for v in a.values()), sum(len(v)-1 for v in b.values()))
d=[k for k in a if a[k]!=b.get(k)]
print("다른 문서", len(d))
for k in d[:60]: print("  ",k,[i for i,(x,y) in enumerate(zip(a[k],b[k])) if x!=y][:8],len(a[k])-1,len(b[k])-1)
print("=== PAGES DONE")
PY
git -C "$src" worktree remove -f "$work"
