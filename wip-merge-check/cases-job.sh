#!/usr/bin/env bash
# cases-job.sh <SHA> <패치|-> <사례 이름>...: 그 커밋(에 패치를 얹어)에서 사례 파일만 돌린다.
set -euo pipefail
sha=$1; patch=$2; shift 2
top=$(pwd); src=$top/engine/rhwp; work=$top/rhwp-cases
if [ ! -d "$src/.git" ]; then mkdir -p engine; git clone --filter=blob:none --no-checkout https://github.com/semanticist21/rhwp.git "$src"; fi
git -C "$src" config maintenance.auto false; git -C "$src" config gc.auto 0
git -C "$src" fetch -q origin "$sha"
missing="$(mktemp -d)"
GIT_NO_LAZY_FETCH=1 git -C "$src" rev-list --objects --missing=print --max-count=1 "$sha" | sed -n 's/^?//p' | split -l 3000 - "$missing/"
for part in "$missing"/*; do
  [ -e "$part" ] || break
  for try in 1 2 3; do
    git -C "$src" -c fetch.negotiationAlgorithm=noop fetch -q origin --no-tags --no-write-fetch-head --recurse-submodules=no --filter=blob:none --stdin < "$part" && break
    [ "$try" -lt 3 ] || exit 1
  done
done
git -C "$src" worktree prune; rm -rf "${work:?}"
git -C "$src" worktree add -q -f --detach "$work" "$sha"
trap 'git -C "$src" worktree remove -f "$work" || true' EXIT
cd "$work"
[ "$patch" = - ] || git apply "$top/$patch"
export RUSTUP_TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)
export CARGO_TARGET_DIR=$top/target RUST_MIN_STACK=67108864
printf '\n[[test]]\nname = "zz_x"\npath = "tests/zz_x.rs"\n' >> Cargo.toml
i=0; : > tests/zz_x.rs
for c in "$@"; do i=$((i+1)); printf '#[path = "cases/%s.rs"]\nmod t%s;\n' "$c" "$i" >> tests/zz_x.rs; done
sed -i.bak 's/^#!\[cfg.*//' $(printf 'tests/cases/%s.rs ' "$@") || true
cargo test -p rhwp --test zz_x -j 4 -- --test-threads 4 2>&1 | grep -v "^warning\|^ *Compiling" | tail -150
echo "=== CASES DONE ${PIPESTATUS[0]}"
