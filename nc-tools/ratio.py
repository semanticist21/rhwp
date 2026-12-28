import re, sys, statistics
def load(p):
    d = {}
    for l in open(p, encoding='utf-8', errors='replace'):
        m = re.search(r'PASS \[\s*([\d.]+)s\] \(\s*(\d+)/\d+\) (.*)', l)
        if m:
            d[m[3].split()[-1]] = (float(m[1]), int(m[2]))
    return d
a, b = load(sys.argv[1]), load(sys.argv[2])
r = sorted((b[k][0] / a[k][0], a[k][0], b[k][0], b[k][1], k) for k in a if k in b and a[k][0] > 3)
print(len(a), len(b), 'common>3s', len(r), 'median ratio', statistics.median(x[0] for x in r))
for q in (.1, .25, .75, .9):
    print(q, round(r[int(len(r) * q)][0], 2))
for lo in range(0, 930, 155):
    s = [x[0] for x in r if lo <= x[3] < lo + 155]
    if s: print('순서', lo, len(s), round(statistics.median(s), 2))
for x in r[-12:]: print('%.1f  %.0f -> %.0f #%d %s' % x)
