ylcc --json jobs logs "$1" 2>/dev/null | python3 -I -c '
import sys,json
print("".join(x.get("text") or "" for x in json.load(sys.stdin) if x.get("stream")!="system"))' | grep -v 'Ignoring unknown'
