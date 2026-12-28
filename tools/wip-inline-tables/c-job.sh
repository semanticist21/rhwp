#!/usr/bin/env bash
# c-job.sh <probe 파일> <이름:sha[+]>…: 엔진마다 probe(와 c-test.rs)를 돌린다. sha 뒤 +는 c-src.patch를 덧댄다.
set -euo pipefail
probe=$1; shift
top=$(pwd); src=$top/engine/rhwp; names=()
[ -d "$src/.git" ] || { mkdir -p engine; git clone -q --filter=blob:none --no-checkout https://github.com/semanticist21/rhwp.git "$src"; }
git -C "$src" config maintenance.auto false; git -C "$src" config gc.auto 0
git -C "$src" fetch -q origin wip/inline-tables hannote/main
trap 'for v in ${names[@]+"${names[@]}"}; do git -C "$src" worktree remove -f "$top/b8-$v" || true; done' EXIT
for vs in "$@"; do v=${vs%%:*}; ref=${vs#*:}; full=$(git -C "$src" rev-parse "${ref%+}^{commit}"); names+=("$v")
  missing="$(mktemp -d)"
  GIT_NO_LAZY_FETCH=1 git -C "$src" rev-list --objects --missing=print --max-count=1 "$full" | sed -n 's/^?//p' | split -l 3000 - "$missing/"
  for part in "$missing"/*; do [ -e "$part" ] || break
    git -C "$src" -c fetch.negotiationAlgorithm=noop fetch -q origin --no-tags --no-write-fetch-head --recurse-submodules=no --filter=blob:none --stdin < "$part"; done
  git -C "$src" worktree prune; git -C "$src" worktree add -q -f --detach "$top/b8-$v" "$full"; [ "$ref" = "${ref%+}" ] || git -C "$top/b8-$v" apply "$top/c-src.patch"
  mkdir -p "$top/b8s-$v/src/bin" "$top/b8s-$v/tests/cases" "$top/b8s-$v/assets"
  cp "$probe" "$top/b8s-$v/src/main.rs"; echo > "$top/b8s-$v/tests/cases/t.rs"; [ ! -f c-test.rs ] || cp c-test.rs "$top/b8s-$v/tests/cases/t.rs"
  mkdir -p "$top/b8s-$v/assets/logo"; cp "$top/b8-$v/assets/logo/logo-16.png" "$top/b8s-$v/assets/logo/"
  printf '[package]\nname = "sweep"\nversion = "0.0.0"\nedition = "2021"\n[workspace]\n[[test]]\nname = "t"\npath = "tests/cases/t.rs"\n[dependencies]\nrhwp = { path = "../b8-%s", default-features = false, features = ["wasm-api"] }\nserde_json = "1"\n[profile.release]\ncodegen-units = 16\n' $v > b8s-$v/Cargo.toml
  cp b8-$v/Cargo.lock b8s-$v/Cargo.lock
done
export RUSTUP_TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "b8-${names[0]}/rust-toolchain.toml")
[ "$(uname -s)" = Darwin ] && export CARGO_BUILD_JOBS=5
for v in "${names[@]}"; do echo "## $v $(date +%T)"; export CARGO_TARGET_DIR=$top/target/b8-$v
  (cd b8s-$v && cargo build --release --bin sweep 2>&1 | grep -E '^error|Finished' -A9 || true)
  (cd b8s-$v && FOUR=$top/b8-$v/samples/issue6565/four-inline-tables.hwpx "$CARGO_TARGET_DIR/release/sweep") > p-$v.txt 2> err-$v.txt || { echo "PANIC"; tail -5 err-$v.txt; }
  [ -z "${DUMP:-}" ] || cat err-$v.txt
  echo "@@BEGIN p-$v.txt"; gzip -9c p-$v.txt | base64 | fold -w 4000; echo "@@END"
  [ ! -f c-test.rs ] || (cd b8s-$v && cargo test --release --test t 2>&1 | grep -E '^error|^test |result|panicked' -A3 || true)
done
echo "=== C DONE $(date +%T)"
