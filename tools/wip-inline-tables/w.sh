#!/usr/bin/env bash
# w.sh <이름> [초]: 작업을 기다리고 끝나면 기록을 out/<이름>.log와 out/<이름>/에 푼다.
H=$HOME/.cache/hannote-parity; end=$((SECONDS+${2:-165})); i=$(cat $H/ids/$1)
while :; do s=$(ylcc jobs show $i 2>/dev/null | python3 -I -c "import json,sys;d=json.load(sys.stdin);print(d.get('state'),d.get('worker_id'),d.get('exit_code'))"); case $s in running*|queued*|waiting*|assigned*|preparing*|pending*) [ $SECONDS -lt $end ] || break; sleep 10;; *) break;; esac; done
echo "$1 $s $(date +%T)"; mkdir -p $H/sync-l566/b8/out/$1; python3 -I $H/sync-l566/rv9/logs.py $i $H/sync-l566/b8/out/$1 > $H/sync-l566/b8/out/$1.log; tail -3 $H/sync-l566/b8/out/$1.log | cut -c1-200
