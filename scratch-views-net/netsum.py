import sys,collections
C=collections.Counter(); D=[]
for l in open(f'/home/user/build/r10/net-{sys.argv[1]}.txt'):
  p,a,b=l.rstrip('\n').split('|',2); g=lambda x: x.split()[0]
  C[(p[0],g(a),g(b))]+=1
  if a!=b: D.append((p,a[:60],b[:60]))
for k,v in sorted(C.items()): print(v,*k)
print(len(D),'differences'); [print(*d,sep=' | ') for d in D[:int(sys.argv[2])]]
