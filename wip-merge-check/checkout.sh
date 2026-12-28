# checkout.sh: `co <SHA>`는 $work에 그 커밋을 꺼내고 toolchain을 맞춘다.
top=$(pwd); src=$top/engine/rhwp; work=$top/rhwp-pages
if [ ! -d "$src/.git" ]; then
  mkdir -p engine
  git clone --filter=blob:none --no-checkout https://github.com/semanticist21/rhwp.git "$src"
fi
export CARGO_TARGET_DIR=$top/target
co() {
  git -C "$src" fetch -q origin "$1"
  missing="$(mktemp -d)"
  GIT_NO_LAZY_FETCH=1 git -C "$src" rev-list --objects --missing=print --max-count=1 "$1" | sed -n 's/^?//p' | split -l 3000 - "$missing/"
  for part in "$missing"/*; do
    [ -e "$part" ] || break
    for try in 1 2 3; do
      git -C "$src" -c fetch.negotiationAlgorithm=noop fetch -q origin --no-tags --no-write-fetch-head --recurse-submodules=no --filter=blob:none --stdin < "$part" && break
      [ "$try" -lt 3 ] || exit 1
    done
  done
  git -C "$src" worktree prune; rm -rf "$work"
  git -C "$src" worktree add -q -f --detach "$work" "$1"
  RUSTUP_TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$work/rust-toolchain.toml"); export RUSTUP_TOOLCHAIN
}
# 만든 탐침은 target 캐시에 커밋·탐침 원본별로 두어 다음 작업이 다시 빌드하지 않는다.
probe() {
  keep="$top/target/ej-bin/$(git -C "$work" rev-parse HEAD)-$(sha256sum ej_probe.rs.py 2>/dev/null | cut -c1-12)"
  if [ ! -x "$keep" ]; then
    python3 -I ej_probe.rs.py "$work"; (cd "$work" && cargo build -q --release -p rhwp --example ej_probe)
    mkdir -p "$top/target/ej-bin"; cp "$CARGO_TARGET_DIR/release/examples/ej_probe" "$keep"
  fi
  cp "$keep" "$1"
}
