#!/usr/bin/env bash
# 엔진 게이트: 기준 커밋(에 패치를 얹어) fmt·clippy·build·nextest를 돌린다. ylcc worker에서 실행한다.
# 사용: engine-gate.sh <기준 SHA> [패치 파일]
# GATE_TESTS: nextest 필터 식을 주면 빠른 게이트(fmt·native clippy·그 테스트만)로 돌고, 비우면 전체 게이트다.
# Linux와 macOS 양쪽에서 같게 돈다(GNU 전용 옵션을 쓰지 않는다).
set -euo pipefail
base="$1"
patch=""
[ -n "${2:-}" ] && patch="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
log="$(pwd)/engine-gate.log"
exec > >(tee "$log") 2>&1

# 맥미니는 GitHub runner·시뮬레이터 worker와 코어를 나눠 쓰므로 CI와 같이 4개로 제한한다.
if [ -z "${CARGO_BUILD_JOBS:-}" ]; then
  if [ "$(uname -s)" = Darwin ]; then export CARGO_BUILD_JOBS=4; else export CARGO_BUILD_JOBS="$(getconf _NPROCESSORS_ONLN)"; fi
fi

# 엔진 캐시 클론(--cache engine). worker마다 처음 한 번만 받는다.
src="$(pwd)/engine/rhwp"
if [ ! -d "$src/.git" ]; then
  mkdir -p engine
  git clone --filter=blob:none --no-checkout https://github.com/semanticist21/rhwp.git "$src"
fi
git -C "$src" fetch -q origin hannote/main
git -C "$src" fetch -q origin "$base" 2>/dev/null || true
# 체크아웃에 맡기면 빠진 파일 십만여 개를 한 번에 청하고, 한 시간이 지나면 연결이 끊겨 받은 것을 모두 버린다. 나눠 받으면
# 끊겨도 받은 묶음은 캐시에 남는다.
missing="$(mktemp -d)"
GIT_NO_LAZY_FETCH=1 git -C "$src" rev-list --objects --missing=print --max-count=1 "$base" | sed -n 's/^?//p' | split -l 3000 - "$missing/"
for part in "$missing"/*; do
  [ -e "$part" ] || break
  echo "받는 중: $(basename "$part")"
  for try in 1 2 3; do
    git -C "$src" -c fetch.negotiationAlgorithm=noop fetch -q origin --no-tags --no-write-fetch-head --recurse-submodules=no --filter=blob:none --stdin < "$part" && break
    [ "$try" -lt 3 ] || exit 1
  done
done
rm -rf "$missing"
work="$(pwd)/rhwp-gate"
git -C "$src" worktree prune
git -C "$src" worktree add -f --detach "$work" "$base"
trap 'git -C "$src" worktree remove -f "$work" || true' EXIT
cd "$work"
[ -z "$patch" ] || git apply --index "$patch"

# 엔진이 정한 채널(rust-toolchain.toml)을 직접 지정한다. worker 호스트의 기본 툴체인이 앞서면 CI와 다른 lint가 나온다.
RUSTUP_TOOLCHAIN="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)"
test -n "$RUSTUP_TOOLCHAIN" || { echo "rust-toolchain.toml에 channel이 없습니다"; exit 1; }
export RUSTUP_TOOLCHAIN
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component clippy,rustfmt --target wasm32-unknown-unknown

# nextest는 미리 빌드한 판을 CARGO_HOME에 한 번만 받는다.
if ! cargo nextest --version >/dev/null 2>&1; then
  case "$(uname -s)-$(uname -m)" in
    Darwin-*) nextest=mac ;;
    Linux-aarch64|Linux-arm64) nextest=linux-arm ;;
    *) nextest=linux ;;
  esac
  mkdir -p "${CARGO_HOME:-$HOME/.cargo}/bin"
  # 받을 때마다 달라지는 latest 대신 판을 고정한다.
  curl -LsSf "https://get.nexte.st/0.9.150/$nextest" | tar zxf - -C "${CARGO_HOME:-$HOME/.cargo}/bin"
fi

# 파생 통합 suite를 만들어야 all-targets clippy·nextest가 CI와 같은 대상을 본다.
node scripts/rust-test-suite-manifest.mjs --prepare
export CARGO_TARGET_DIR="$(dirname "$work")/target"

nextest=(cargo nextest run --locked --workspace --no-fail-fast)
echo "=== FMT"; cargo fmt --all -- --check
if [ -n "${GATE_TESTS:-}" ]; then
  echo "=== CLIPPY native"; cargo clippy --locked -- -D warnings
  echo "=== NEXTEST (filter)"; "${nextest[@]}" -E "$GATE_TESTS"
  echo "=== QUICK GATE OK"; exit 0
fi
# workspace all-targets clippy가 native lib clippy와 dev build를 함께 덮으므로 둘은 따로 돌리지 않는다.
echo "=== CLIPPY wasm"; cargo clippy --locked -p rhwp --lib --target wasm32-unknown-unknown -- -D warnings
echo "=== CLIPPY workspace"; cargo clippy --locked --workspace --all-targets -- -D warnings
# 전체 nextest는 본 저장소 CI처럼 release-test(최적화) 프로파일로 돈다. dev 빌드로는 렌더·왕복 테스트가 열 배 넘게 느려 게이트 시간 대부분을 차지했다.
# 빠른 게이트는 몇 개 테스트만 돌므로 증분 빌드가 빠른 dev 프로파일에 둔다.
echo "=== NEXTEST"; "${nextest[@]}" --cargo-profile release-test
echo "=== GATE OK"
