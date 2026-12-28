"""many.py <탐침> <목록> <저장소> <출력> <시간 제한> <인자...>: 문서마다 탐침을 돌려 `문서\t줄`을 적는다. {}는 문서 자리다."""
import concurrent.futures as f, os, subprocess, sys
exe, listed, repo, out, limit = sys.argv[1:6]; args = sys.argv[6:]
def one(path):
    cmd = [exe] + [os.path.join(repo, path) if a == "{}" else a for a in args]
    try:
        r = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=float(limit))
        lines = r.stdout.decode("utf-8", "replace").splitlines()
        return path, lines if r.returncode == 0 else lines + [f"EXIT {r.returncode}"]
    except subprocess.TimeoutExpired as e:
        return path, (e.stdout or b"").decode("utf-8", "replace").splitlines() + ["TIMEOUT"]
with f.ThreadPoolExecutor(os.cpu_count()) as pool, open(out, "w") as w:
    for path, lines in pool.map(one, open(listed).read().splitlines()):
        for line in lines: w.write(path + "\t" + line + "\n")
