"""pages.py <rhwp 실행 파일> <문서 목록> <저장소> <출력>: 문서마다 쪽 SVG의 해시를 적는다."""
import concurrent.futures as f, hashlib, os, subprocess, sys, tempfile
exe, listed, repo, out = sys.argv[1:5]
def one(path):
    with tempfile.TemporaryDirectory() as d:
        try:
            r = subprocess.run([exe, "export-svg", os.path.join(repo, path), "-o", d], capture_output=True, timeout=600)
        except subprocess.TimeoutExpired:
            return path, "timeout", []
        pages = sorted(os.listdir(d))
        return path, str(r.returncode), [p + ":" + hashlib.sha256(open(os.path.join(d, p), "rb").read()).hexdigest()[:16] for p in pages if p.endswith(".svg")]
paths = open(listed).read().splitlines()
with f.ThreadPoolExecutor(os.cpu_count()) as pool, open(out, "w") as w:
    for path, code, pages in pool.map(one, paths):
        w.write("\t".join([path, code, *pages]) + "\n")
