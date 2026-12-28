# nc-cmp.py <옛> <새>: 중첩 표 훑기 결과를 견준다. 칸 = 쪽 수, 빠짐, 겹쳐 그림, 잘림, 런 겹침, 자리.
import sys, collections
def load(p):
    r = {}
    for l in open(p, encoding="utf-8", errors="replace"):
        x = l.rstrip("\n").split("\t")
        if len(x) >= 5: r[tuple(x[1:4])] = x[4:]
    return r
r = [load(p) for p in sys.argv[1:]]
for i, x in enumerate(r): print("줄", i + 1, len(x), "문서", len({k[0] for k in x}), "문제", {n: sum(1 for v in x.values() if len(v) > 5 and v[j] != "0") for j, n in ((1, "빠짐"), (2, "두번"), (3, "잘림"), (4, "겹침"))}, "panic", sum(v[0] == "panic" for v in x.values()))
if len(r) < 2:
    for k, v in r[0].items():
        if len(v) > 5 and (v[1] != "0" or v[2] != "0"): print(*k, *v)
    sys.exit()
a, b = r[0], r[-1]
n = collections.Counter(); out = collections.defaultdict(list)
for k in sorted(set(a) | set(b)):
    x, y = a.get(k), b.get(k)
    if x is None or y is None: n["한쪽만"] += 1; out["한쪽만"].append((k, x, y)); continue
    if x[:6] == y[:6]: n["같음"] += 1; continue
    if len(x) < 6 or len(y) < 6: out["panic"].append((k, x, y)); continue
    c = []
    for j, w in ((0, "쪽"), (1, "빠짐"), (2, "두번"), (3, "잘림"), (4, "겹침")):
        if int(x[j]) != int(y[j]): c.append(w + ("늘" if int(y[j]) > int(x[j]) else "줄"))
    w = "+".join(c) or "자리만"; n[w] += 1; out[w].append((k, x, y))
print(dict(n))
for w, l in out.items():
    print("==", w, len(l))
    for k, x, y in l[:60]: print("  ", *k, "|", *(x or ["-"]), "|", *(y or ["-"]))
