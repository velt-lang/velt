"""graph of a debug build: g.py DIR  -> DIR/graph.pkl"""
import subprocess,re,collections,bisect,sys,pickle,os,glob
D=sys.argv[1]
def parse(objs):
    size={};kind={};E=collections.defaultdict(set);und={}
    for OBJ,tag in objs:
        sec={}
        for l in subprocess.run(['readelf','-SW',OBJ],capture_output=True,text=True).stdout.splitlines():
            m=re.match(r'\s*\[\s*(\d+)\]\s+(\S+)',l)
            if m: sec[m[1]]=m[2]
        syms=[];at=collections.defaultdict(list);
        for l in subprocess.run(['readelf','-sW',OBJ],capture_output=True,text=True).stdout.splitlines():
            f=l.split()
            if len(f)<8 or not f[0][:-1].isdigit(): syms.append(None) if len(f)>1 and f[0][:-1].isdigit() else None; continue
            i=int(f[0][:-1]); n=f[7]; loc=f[4]=='LOCAL'
            key=n if not (loc and tag) else tag+':'+n
            if loc and not tag and n in size: key=n+'#'+str(i)
            if f[3] in('FUNC','OBJECT') and f[6]!='UND':
                size[key]=int(f[2],0); kind[key]=f[3]; at[f[6]].append((int(f[1],16),key))
        for v in at.values(): v.sort()
        starts={k:[a for a,_ in v] for k,v in at.items()}
        names={k for v in at.values() for _,k in v}
        def owner(s,off):
            v=starts.get(s)
            if not v: return None
            i=bisect.bisect_right(v,off)-1; return at[s][i][1] if i>=0 else None
        byname=collections.defaultdict(list)
        for k,v in sec.items(): byname[v].append(k)
        cur=None
        for l in subprocess.run(['readelf','-rW',OBJ],capture_output=True,text=True).stdout.splitlines():
            m=re.match(r"Relocation section '\.rela?(\S+)' at",l)
            if m:
                cur=None if any(x in m[1] for x in('debug','eh_frame')) else m[1]; continue
            f=l.split()
            if cur is None or len(f)<5 or not re.match(r'^[0-9a-f]{16}$',f[0]): continue
            o=owner(byname[cur][0],int(f[0],16))
            if o is None: o=(tag or 'x.o')+':'+cur; size.setdefault(o,0); kind.setdefault(o,'OBJECT')
            t=f[4]
            if t in byname:
                add=int(f[6],16)*(-1 if f[5]=='-' else 1) if len(f)>6 else 0
                t=owner(byname[t][0],add) or owner(byname[t][0],add+4)
                if t is None: continue
            elif tag and tag+':'+t in names: t=tag+':'+t
            E[o].add(t)
    return size,kind,E
main=parse([(D+'/x.o','')])
std=parse([(o,os.path.basename(o)) for o in sorted(glob.glob(D+'/x.std/*.o'))]+[(D+'/x.entry.o','entry')])
pickle.dump((main,std),open(D+'/graph.pkl','wb'))
print('x.o functions',sum(k=='FUNC' for k in main[1].values()),'std objs functions',sum(k=='FUNC' for k in std[1].values()))
