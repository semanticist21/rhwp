#!/usr/bin/env bash
# ej.sh <fedora|mini|mac|win> <이름> <시간제한 초> <명령...>: 캐시가 있는 폴더에서 엔진 작업을 내고 id를 남긴다.
set -eu
w=$1 name=$2 t=$3; shift 3; H=~/.cache/hannote-parity; mkdir -p $H/ids
case $w in
 fedora) cd /Users/kkomi/code/hannote; W=fedora-native; in=(--input scripts/engine-gate.sh); E=(--environment rust-1.99.1)
  # scratchpad는 gitignore라 입력에서 빠지므로 스크립트를 명령에 실어 보낸다.
  # 리눅스는 인자 하나를 128KB까지만 받는다. 스크립트는 모두, 패치는 명령이나 그 명령의 스크립트가 부르는 것만 싣는다.
  f=(); for p in scratchpad/ej/*; do n=${p##*/}
   case $n in *.sh|*.py) f+=("$n"); continue;; esac
   refs=$*; for a in $*; do case $a in *.sh) [ -f "scratchpad/ej/$a" ] && refs+=" $(cat "scratchpad/ej/$a")";; esac; done
   case $refs in *"$n"*) f+=("$n");; esac
  done
  b=$(COPYFILE_DISABLE=1 tar czf - -C scratchpad/ej "${f[@]}" | base64 | tr -d '\n')
  [ ${#b} -lt 125000 ] || { echo "ej.sh: 실을 파일이 너무 큽니다(${#b}자): ${f[*]}" >&2; exit 1; }
  [ -z "${EJ_DRY:-}" ] || { echo "${#b} ${f[*]}"; exit 0; }
  set -- bash -c "echo $b | base64 -d | tar xzf - && $*";;
 mini) cd $H/sync-l566/job; W=macmini-native; in=(--input .); E=(--environment rust-1.99.1);;
 mac) mkdir -p ~/.cache/stack-1223/full3; cd ~/.cache/stack-1223/full3; W=macbook-native; in=(--input .); E=(--environment rust-1.99.1);;
 win) mkdir -p $H/win; cd $H/win; W=windows-container; in=(--input .); E=();;
esac
ylcc --json run --detach "${in[@]}" ${E[@]+"${E[@]}"} --cache engine --cache target --worker $W --timeout $t -- "$@" > $H/ids/$name.json 2> $H/ids/$name.err || { cat $H/ids/$name.err; exit 1; }
cat $H/ids/$name.json $H/ids/$name.err | grep -oE '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}' | head -1 | tee $H/ids/$name
