"""sweep-cmp.py: sweep-1.tsv(앞)·sweep-2.tsv(뒤)·sweep-3.tsv(뒤를 한 번 더). 편집마다 화면·다시 연 문서·되돌린 문서를 견준다."""
import collections
def load(n):
    d = {}
    for l in open(n):
        v = l.rstrip("\n").split("\t"); d[(v[0], v[1])] = v[2] if len(v) > 2 else v[1]
    return d
a, b, c = (load(f"sweep-{i}.tsv") for i in (1, 2, 3))
def judge(v):
    p = v.split("|")
    if len(p) != 4: return (v[:60],) * 3
    o, l, r, u = (x.split(",") for x in p)
    t = lambda x: [i.split(":")[0] for i in x]
    return ("쪽" if l[0] != r[0] else "글" if t(l) != t(r) else "그림" if l != r else "같음", "쪽" if o[0] != u[0] else "글" if t(o) != t(u) else "그림" if o != u else "같음", l[0])
print("편집", len(a), len(b))
for name, d in (("앞", a), ("뒤", b)):
    print(name, "화면↔다시 연 문서", collections.Counter(judge(v)[0] for v in d.values()).most_common(8), "| 되돌림↔처음", collections.Counter(judge(v)[1] for v in d.values()).most_common(8))
rank = {"같음": 0, "그림": 1, "글": 2, "쪽": 3}
for what, at in (("화면↔다시 연 문서", 0), ("되돌림↔처음", 1)):
    for sign, head in ((1, "나빠진"), (-1, "나아진")):
        rows = [(k, judge(a[k])[at], judge(b[k])[at]) for k in a if k in b]
        rows = [r for r in rows if (rank.get(r[2], 9) - rank.get(r[1], 9)) * sign > 0]
        print(f"=== {what} {head} 편집 {len(rows)}"); [print("  ", *k, x, "→", y, a[k].split("|")[1:2][0].split(",")[0] if "|" in a[k] else "", b[k].split("|")[1].split(",")[0] if "|" in b[k] else "") for k, x, y in rows[:90]]
live = [k for k in a if k in b and judge(a[k])[2] != judge(b[k])[2]]
print("=== 편집 뒤 쪽 수가 두 엔진에서 다른 편집", len(live)); [print("  ", *k, judge(a[k])[2], judge(b[k])[2]) for k in live[:120]]
odd = [k for k in b if b[k] != c.get(k)]
print("=== 같은 엔진인데 다시 돌리면 다른 편집", len(odd)); [print("  ", *k, [i for i, (x, y) in enumerate(zip(b[k].split("|"), c[k].split("|"))) if x != y] if k in c else "없음") for k in odd[:60]]
