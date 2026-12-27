import sys,re,subprocess,collections
n=sys.argv[1]; c=collections.Counter()
for l in open(f'{n}.cg'):
    m=re.match(r'(0x[0-9a-f]+) \S+ (\d+)$',l)
    if m: c[int(m[1],16)]+=int(m[2])
o=subprocess.run(['objdump','-d','--no-show-raw-insn',n],capture_output=True,text=True).stdout.split('\n')
for l in o:
    m=re.match(r'\s*([0-9a-f]+):\t(.*)',l)
    if m:
        a=int(m[1],16); v=c[a] or c[a+0x400000] or c[a+0x108000] 
        if v>1500000: print(v,m[1],m[2][:90])
