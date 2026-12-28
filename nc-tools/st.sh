ylcc --json jobs list --limit ${1:-14} 2>/dev/null | python3 -I -c '
import sys,json
d=json.load(sys.stdin); d=d if isinstance(d,list) else d.get("jobs",d)
for j in d: print(j["id"][:8],j["state"],j.get("worker_id"))'
