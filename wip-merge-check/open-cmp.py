"""open-cmp.py <앞 탐침> <뒤 탐침> <저장소>: open-1.tsv·open-2.tsv에서 쪽 수나 쪽 글이 달라진 문서를 한컴 PDF와 견준다."""
import collections, os, re, subprocess, sys
exe = sys.argv[1:3]; repo = sys.argv[3]
def load(n): return {l.split("\t")[0]: l.rstrip("\n").split("\t")[1:] for l in open(n)}
a, b = load("open-1.tsv"), load("open-2.tsv")
def texts(v): return [x.split(":")[0] for x in v]
draw = [k for k in a if a[k] != b.get(k)]
text = [k for k in draw if texts(a[k]) != texts(b[k])]
print("문서", len(a), "쪽", sum(len(v) - 1 for v in a.values()), sum(len(v) - 1 for v in b.values()))
print("그림이 달라진 문서", len(draw), "| 쪽 수나 쪽 글이 달라진 문서", len(text), "| 쪽 수", sum(a[k][0] != b[k][0] for k in text))
pdfs = collections.defaultdict(list)
for root, _, names in os.walk(repo + "/pdf"):
    for n in names:
        if n.lower().endswith(".pdf"): pdfs[re.sub(r"-(20\d\d|hwp|hwpx|hancom.*)$", "", n[:-4])].append(os.path.join(root, n))
def norm(s): return re.sub(r"\s+", "", s)
def grams(s): s = norm(s); return collections.Counter(s[i:i + 4] for i in range(max(0, len(s) - 3)))
def score(pages, ref):
    hit = tot = 0
    for i in range(max(len(pages), len(ref))):
        x = grams(pages[i]) if i < len(pages) else collections.Counter(); y = grams(ref[i]) if i < len(ref) else collections.Counter()
        hit += 2 * sum((x & y).values()); tot += sum(x.values()) + sum(y.values())
    return hit / tot if tot else 1.0
def ours(e, p):
    r = subprocess.run([e, "text", os.path.join(repo, p)], capture_output=True, timeout=900); return r.stdout.decode("utf-8", "replace").rstrip("\n").split("\f")
for k in text:
    x, y = ours(exe[0], k), ours(exe[1], k)
    moved = [i + 1 for i in range(max(len(x), len(y))) if (x[i:i + 1] != y[i:i + 1])]
    print(f"* {k} 쪽 {a[k][0]}→{b[k][0]} 달라진 쪽 {moved[:12]}{'…' if len(moved) > 12 else ''} ({len(moved)})")
    stem = os.path.splitext(os.path.basename(k))[0]
    for p in sorted(pdfs.get(stem, []))[:6]:
        r = subprocess.run(["pdftotext", "-layout", p, "-"], capture_output=True)
        ref = r.stdout.decode("utf-8", "replace").split("\f")[:-1]
        if not ref: print("    PDF 글 없음", p); continue
        s1, s2 = score(x, ref), score(y, ref)
        print(f"    PDF {os.path.relpath(p, repo)} {len(ref)}쪽: 앞 {len(x)}쪽 {s1:.4f} 뒤 {len(y)}쪽 {s2:.4f} {'뒤가 가깝다' if s2 > s1 + 1e-4 else '앞이 가깝다' if s1 > s2 + 1e-4 else '같다'}")
    for i in moved[:2]:
        p, q = (x[i - 1] if i <= len(x) else ""), (y[i - 1] if i <= len(y) else "")
        n = next((j for j, (c, d) in enumerate(zip(p, q)) if c != d), min(len(p), len(q)))
        print(f"    {i}쪽 {n}자 앞 {p[max(0, n - 15):n + 40]!r}\n    {i}쪽 {n}자 뒤 {q[max(0, n - 15):n + 40]!r}")
print("=== 그림만 달라진 문서"); [print("  ", k, [i for i, (p, q) in enumerate(zip(a[k], b[k])) if p != q][:10]) for k in draw if k not in text]
