# unb.py <로그> <출력>: 훑기 결과를 로그에서 꺼낸다.
import sys,re,base64,gzip
t=open(sys.argv[1],errors='replace').read()
m=re.search(r'=== B64 (\S+)\s*\n(.*?)=== B64END',t,re.S)
open(sys.argv[2],'wb').write(gzip.decompress(base64.b64decode(re.sub(r'[^A-Za-z0-9+/=]','',m.group(2)))))
print(m.group(1))
