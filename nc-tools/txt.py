import sys,json
d=json.load(open(sys.argv[1]))
sys.stdout.write("".join(x.get("text") or "" for x in d if x.get("stream")!="system" and 'Ignoring unknown extended' not in (x.get("text") or "")))
