#!/usr/bin/env bash
# log.sh <id> <출력 파일>: 끝날 때까지 기다린 뒤 stdout·stderr를 파일로 적는다.
ylcc --json jobs wait "$1" > "$2.wait" 2>&1
ylcc --json jobs logs "$1" 2>/dev/null | python3 -I -c '
import sys,json
d=json.load(sys.stdin)
print("".join(x.get("text") or "" for x in d if x.get("stream")!="system"))' | grep -v 'Ignoring unknown extended' > "$2"
ylcc --json jobs show "$1" | grep -E '"(state|exit_code)"' | head -2
wc -l "$2"; tail -3 "$2"
