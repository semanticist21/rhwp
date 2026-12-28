import sys,re,collections
d=sys.argv[1]; n=int(sys.argv[2]) if len(sys.argv)>2 else 6
L=lambda v:{l.split('\t')[0]:l.rstrip('\n').split('\t')[1:] for l in open(f'{d}/p-{v}.txt')}
o,w=L('old'),L('new')
F=['OVER','UP','TEXT','OFF','DIFF','PANIC']
fl=lambda r:{f for f in F if any(f in c.split('[')[0].split() for c in r[:3])}
pg=lambda r:[int(m) for m in re.findall(r'\bp(\d+)',' '.join(r[:3]))]
for k,x in (('old',o),('new',w)): print(k,len(x),collections.Counter(f for r in x.values() for f in fl(r)),'pages',sum(pg(r)[0] for r in x.values() if pg(r)))
worse=collections.defaultdict(list)
for k in w:
  if k not in o: continue
  for f in fl(w[k])-fl(o[k]): worse[f].append(k)
  if pg(w[k])>pg(o[k]): worse['PAGES'].append(k)
for f,ks in worse.items():
  print('== WORSE',f,len(ks))
  for k in ks[:n]:
    print(' ',k); print('    old',' | '.join(o[k])[:420]); print('    new',' | '.join(w[k])[:700])
print('still',{f:len([k for k in w if f in fl(w[k])]) for f in F})
