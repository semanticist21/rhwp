#!/usr/bin/env bash
# nc-job.sh <SHA,...> <할 일...>: 커밋마다 nc-probe.rs를 짓고 돌린다. 할 일의 %는 빈칸이다.
set -euo pipefail
top=$(pwd); src=$top/engine/rhwp
[ -d "$src/.git" ] || { mkdir -p engine; git clone -q --filter=blob:none --no-checkout https://github.com/semanticist21/rhwp.git "$src"; }
git -C "$src" config maintenance.auto false; git -C "$src" config gc.auto 0
shas=$1; shift; i=0
for sha in ${shas//,/ }; do i=$((i+1)); w=$top/nc-w$i
  git -C "$src" fetch -q origin "$sha"
  missing="$(mktemp -d)"
  GIT_NO_LAZY_FETCH=1 git -C "$src" rev-list --objects --missing=print --max-count=1 "$sha" | sed -n 's/^?//p' | split -l 3000 - "$missing/"
  for part in "$missing"/*; do [ -e "$part" ] || break
    for try in 1 2 3; do git -C "$src" -c fetch.negotiationAlgorithm=noop fetch -q origin --no-tags --no-write-fetch-head --recurse-submodules=no --filter=blob:none --stdin < "$part" && break; [ $try -lt 3 ] || exit 1; done; done
  git -C "$src" worktree prune; git -C "$src" worktree add -q -f --detach "$w" "$sha"
  if [ -n "${DEBUGP:-}" ]; then git -C "$w" apply "$top/nc-debug.patch"; fi
  mkdir -p "nc-p$i/src"; cp nc-probe.rs "nc-p$i/src/main.rs"
  printf '[package]\nname = "nc-probe"\nversion = "0.0.0"\nedition = "2021"\n[workspace]\n[dependencies]\nrhwp = { path = "../nc-w%s", default-features = false, features = ["wasm-api"] }\nserde_json = "1"\n[profile.release]\ncodegen-units = 16\n' $i > "nc-p$i/Cargo.toml"
  cp "$w/Cargo.lock" "nc-p$i/Cargo.lock"
  export RUSTUP_TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$w/rust-toolchain.toml")
  if [ "$(uname -s)" = Darwin ]; then export CARGO_BUILD_JOBS=5; fi
  echo "build $i $sha $(date +%T)"
  (cd "nc-p$i" && CARGO_TARGET_DIR=$top/target/nc-$i cargo build --release 2>&1 | grep -E '^error|Finished' -A9)
  cp "target/nc-$i/release/nc-probe" "nc-b$i"
done
trap 'for k in $(seq $i); do git -C "$src" worktree remove -f "$top/nc-w$k" || true; done' EXIT
export RHWP_DIAG_CELL_UNITS="${UNITS:-}"
for what in "$@"; do
 if [ "$what" = sweep ]; then
  # 문서마다 결과 파일을 캐시에 남겨 끊겨도 이어 돈다.
  cat > nc-one.sh <<'EOS'
o=$1/$(printf %s "$3" | md5sum | cut -c1-32); [ -e "$o" ] && exit 0
timeout "${DOCT:-3600}" "$2" sweep "$3" 2>/dev/null > "$o.r"; [ $? = 124 ] && printf '@T\t%s\t시간 초과\n' "$3" >> "$o.r"; grep '^@[ST]' "$o.r" > "$o.t" || true
mv "$o.t" "$o"
EOS
  p=$(md5sum nc-probe.rs | cut -c1-8)
  for k in $(seq $i); do sha=$(git -C "nc-w$k" rev-parse --short=12 HEAD); d=$top/target/nc-sweep/$sha-$p; mkdir -p "$d"
   echo "## [$k] sweep $sha $(ls "$d" | wc -l) $(nproc)코어 $(date +%T)"
   (while sleep 120; do echo "진행 $(ls "$d" | wc -l) $(date +%T)"; done) & w=$!
   (cd "nc-w$k" && git ls-files | grep -iE '\.hwpx?$' | grep -E "${ONLY:-^(samples|tests)/}" | tr '\n' '\0' | xargs -0 -P "${JOBS:-12}" -I{} bash "$top/nc-one.sh" "$d" "$top/nc-b$k" {})
   kill $w; find "$d" -type f ! -name '*.[tr]' -print0 | xargs -0 cat > "nc-s$k"; echo "=== B64 $sha"; gzip -9c "nc-s$k" | base64; echo "=== B64END"; done
  continue
 fi
 for k in $(seq $i); do echo "## [$k] $what $(date +%T)"
  (cd "nc-w$k" && "$top/nc-b$k" ${what//%/ } 2>&1 | awk '!/^(DIAG|NCD)/ || !s[$0]++' || true); done; done
echo "=== NC DONE $(date +%T)"
