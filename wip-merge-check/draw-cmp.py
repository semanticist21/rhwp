"""draw-cmp.py <앞 탐침> <뒤 탐침> <저장소> <문서마다 쪽 수>: 그림이 달라진 쪽을 나누고 한컴 PDF의 낱말 자리에 댄다.

`draw-cmp.py --self-test`는 자리 비교만 검사한다."""
import collections, concurrent.futures as f, os, re, statistics as st, subprocess, sys, tempfile
from xml.etree import ElementTree as T

def tag(e): return e.tag.split("}")[-1]
def read(path):
    """(글자 [(글, x, y, 나머지 속성)], 그 밖의 요소 Counter)"""
    texts, rest = [], collections.Counter()
    for e in T.parse(path).getroot().iter():
        a = {k.split("}")[-1]: v for k, v in e.attrib.items()}
        if tag(e) == "text":
            body = "".join(e.itertext())
            if body.strip():
                x, y = (float(re.split(r"[ ,]", a.pop(k, "0"))[0] or 0) for k in "xy")
                texts.append((body.strip(), x, y, a))
        elif tag(e) not in ("svg", "g", "defs", "tspan", "style", "title"):
            r = lambda v: re.sub(r"-?\d+\.\d+", lambda m: f"{float(m[0]):.1f}", v)
            rest[(tag(e), tuple(sorted((k, r(v)[:300]) for k, v in a.items() if k != "id")))] += 1
    return texts, rest
def chars(texts):
    s, pos = [], []
    for body, x, y, _ in texts:
        for c in body:
            if not c.isspace(): s.append(c); pos.append((x, y))
    return "".join(s), pos
def words(pdf, page):
    r = subprocess.run(["pdftotext", "-bbox", "-f", str(page), "-l", str(page), pdf, "-"], capture_output=True, timeout=120)
    out = []
    for m in re.finditer(r'<word xMin="([\d.-]+)" yMin="([\d.-]+)" xMax="([\d.-]+)" yMax="([\d.-]+)">(.*?)</word>', r.stdout.decode("utf-8", "replace")):
        x0, y0, _, y1 = (float(v) * 96 / 72 for v in m.groups()[:4]); out.append((m[5], x0, y0 + 0.8 * (y1 - y0)))
    return out
def near(s, pos, w, x, y):
    best, at = None, s.find(w)
    while at >= 0:
        d = abs(pos[at][0] - x) + abs(pos[at][1] - y)
        if best is None or d < best[0]: best = (d, pos[at])
        at = s.find(w, at + 1)
    return best and best[1]
def judge(old, new, ref):
    """움직인 낱말의 한컴 자리까지 평균 거리(앞, 뒤, 낱말 수). 움직이지 않은 낱말로 글꼴 차이를 뺀다."""
    a, b = chars(old), chars(new); still, moved = [], []
    for w, x, y in ref:
        if len(w) < 2: continue
        p, q = near(*a, w, x, y), near(*b, w, x, y)
        if not p or not q: continue
        (moved if abs(p[0] - q[0]) + abs(p[1] - q[1]) > 0.3 else still).append((x, y, p, q))
    if not moved: return None
    oy = st.median(p[1] - y for _, y, p, _ in still) if len(still) >= 5 else 0.0
    d = lambda v, x, y: min(60.0, abs(v[0] - x) + abs(v[1] - oy - y))
    return st.mean(d(p, x, y) for x, y, p, _ in moved), st.mean(d(q, x, y) for x, y, _, q in moved), len(moved)
def kinds(old, new):
    (ta, ra), (tb, rb) = old, new; out = []
    if [t[0] for t in ta] == [t[0] for t in tb]:
        shift = [max(abs(p[1] - q[1]), abs(p[2] - q[2])) for p, q in zip(ta, tb)]
        n = sum(s > 0.05 for s in shift)
        if n: out.append(f"글자리 {n}/{len(ta)} 최대{max(shift):.1f}")
        at = collections.Counter(k for p, q in zip(ta, tb) for k in set(p[3]) | set(q[3]) if p[3].get(k) != q[3].get(k))
        out += [f"글속성:{k} {n}" for k, n in at.most_common(4)]
    else: out.append(f"글자 {len(ta)}→{len(tb)}")
    gone, came = ra - rb, rb - ra
    g, c = (collections.Counter(k[0] for k in x.elements()) for x in (gone, came))
    out += [f"{t} -{g[t]}+{c[t]}" for t in sorted(set(g) | set(c))]
    return out or ["순서·묶음만"]
def main():
    e1, e2, repo, cap = sys.argv[1:4] + [int(sys.argv[4])]
    load = lambda n: {l.split("\t")[0]: l.rstrip("\n").split("\t")[1:] for l in open(n)}
    a, b = load("open-1.tsv"), load("open-2.tsv")
    pdfs = collections.defaultdict(list)
    for root, _, names in os.walk(repo + "/pdf"):
        for n in names:
            if n.lower().endswith(".pdf"): pdfs[re.sub(r"-(20\d\d|hwp|hwpx|hancom.*)$", "", n[:-4])].append(os.path.join(root, n))
    def pagecount(p):
        r = subprocess.run(["pdfinfo", p], capture_output=True, text=True, errors="replace"); m = re.search(r"Pages:\s+(\d+)", r.stdout); return int(m[1]) if m else 0
    def one(doc):
        bad = [i for i, (x, y) in enumerate(zip(a[doc], b[doc])) if x != y and i > 0]
        pick = bad[:cap]; rows = []
        if not pick: return doc, bad, [], ""
        with tempfile.TemporaryDirectory() as d:
            for i, e in enumerate((e1, e2)):
                subprocess.run([e, "pages", os.path.join(repo, doc), f"{d}/{i}", ",".join(map(str, pick))], capture_output=True, timeout=900, check=True)
            stem = os.path.splitext(os.path.basename(doc))[0]
            ref = next((p for p in sorted(pdfs.get(stem, []), reverse=True) if pagecount(p) == len(a[doc]) - 1), "")
            for p in pick:
                old, new = read(f"{d}/0-{p}.svg"), read(f"{d}/1-{p}.svg")
                rows.append((p, kinds(old, new), judge(old[0], new[0], words(ref, p)) if ref else None))
        return doc, bad, rows, ref
    docs = [k for k in a if a[k] != b.get(k)]
    total = collections.Counter(); better, worse = [], []
    with f.ThreadPoolExecutor(os.cpu_count()) as pool:
        def safe(k):
            try: return one(k)
            except Exception as e: return k, [], [], f"실패 {e!r}"[:200]
        for doc, bad, rows, ref in pool.map(safe, docs):
            print(f"* {doc} {len(bad)}쪽 {'PDF ' + os.path.relpath(ref, repo) if ref.startswith('/') else ref}")
            for p, k, j in rows:
                for x in k: total[re.sub(r"[ -].*", "", x)] += 1
                print(f"   {p}: {' · '.join(k)}" + (f" | 한컴까지 {j[0]:.2f}→{j[1]:.2f} ({j[2]}낱말)" if j else ""))
                if j: (better if j[1] < j[0] - 0.05 else worse if j[1] > j[0] + 0.05 else []).append((j[1] - j[0], j[2], doc, p, j[0], j[1]))
    print("=== 종류", total.most_common())
    print("=== 한컴에 가까워진 쪽", len(better), "멀어진 쪽", len(worse))
    for w in sorted(worse, key=lambda w: -w[0] * w[1]): print(f"   멀어짐 {w[2]} {w[3]}쪽 {w[4]:.2f}→{w[5]:.2f} ({w[1]}낱말)")
def spots(repo, pdf, page, *svgs):
    """엔진마다 다른 자리에 둔 낱말: 한컴 자리와의 차이(x, y)를 엔진 순서로 적는다."""
    eng = [chars(read(v)[0]) for v in svgs]; rows = []
    for w, x, y in words(pdf, page):
        at = [near(*e, w, x, y) for e in eng]
        if len(w) < 2 or None in at: continue
        d = [(p[0] - x, p[1] - y) for p in at]
        spread = max(abs(p[0] - q[0]) + abs(p[1] - q[1]) for p in at for q in at)
        if spread > 0.3: rows.append((spread, w, x, y, d))
    print(f"   움직인 낱말 {len(rows)}")
    for _, w, x, y, d in sorted(rows, key=lambda r: -r[0])[:9]: print(f"   {w[:14]} 한컴({x:.0f},{y:.0f}) " + " ".join(f"({a:+.1f},{b:+.1f})" for a, b in d))
if sys.argv[1:2] == ["--spots"]: spots(sys.argv[2], sys.argv[3], int(sys.argv[4]), *sys.argv[5:])
elif sys.argv[1:] == ["--self-test"]:
    t = lambda y: [(c, 10.0 * i, y, {}) for i, c in enumerate("가나다라")] + [(c, 10.0 * i, 200.0, {}) for i, c in enumerate("마바사아자차카타파하")]
    ref = [("가나", 0, 95)] + [(w, 20.0 * i, 198) for i, w in enumerate(["마바", "사아", "자차", "카타", "파하"])]
    r = judge(t(100.0), t(97.0), ref)
    assert r == (3.0, 0.0, 1), r
    assert kinds((t(100.0), collections.Counter()), (t(97.0), collections.Counter())) == ["글자리 4/14 최대3.0"]
    print("ok")
else: main()
