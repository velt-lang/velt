import sys; sys.argv=['x','none']; exec(open('/home/user/b/lf/lf.py').read())
B='''interface Row { n: number; tag?: string }
interface Table { rows: Row[]; name: string }
const o: any = { name: "a", rows: [{ n: 1, e: 0 }] };
const table = o as Table;
for (const row of table.rows) { row.n = 5; row.tag = "t"; }
console.log(JSON.stringify(o));
'''
X={'freeze':'const fz: any = Object.freeze({ z: 1 });\nfunction put(x: { z: number }): void { x.z = 2; }\ntry { put(fz as { z: number }); } catch (e) { console.log("frozen"); }',
'freezerow':'const fr: any = Object.freeze({ n: 1, tag: "x" });\ntry { (fr as Row).n = 3; } catch (e) { console.log("frozen"); }',
'delrow':'function dl(r: Row): void { delete r.tag; }\ndl(table.rows[0]); console.log("tag" in table.rows[0]);',
'delany':'delete o.rows[0].e; console.log(JSON.stringify(o));',
'delkey':'function dk(x: any, k: string): void { delete x[k]; }\ndk(o.rows[0], "e"); console.log(JSON.stringify(table.rows[0]));',
'inrow':'function has(r: any): boolean { return "e" in r; }\nconsole.log(has(table.rows[0]), has(o.rows[0]));',
'spread':'const sp: Row = { ...o.rows[0], n: 9 }; const all: any = { ...sp }; console.log(JSON.stringify(sp), JSON.stringify(all));',
'rec':'const rc: Record<string, number> = { n: 1 }; const rw: Record<string, number | string> = rc; rw.tag = "q"; console.log(JSON.stringify(rc));',
'recrow':'const rr: any = { n: 1 } as Record<string, any>; const r1 = rr as Row; r1.tag = "w"; console.log(JSON.stringify(rr));',
'static':'class St { static k = 3; q = 1 }\nfunction st(x: any): any { return x.k; }\nconsole.log(st(St), st(o));',
'ret':'function mk(b: boolean): { a: number } | { a: number; c: string } { return b ? { a: 1 } : { a: 2, c: "c" }; }\nconst mm = mk(false); console.log("c" in mm ? mm.c : mm.a);',
'made':'interface Mi { mm: number }\nclass Mc implements Mi { mm = 1; go(): number { return 2 } }\nfunction im(x: Mi | Row): string { return "mm" in x ? "mi" : "row"; }\nconsole.log(im(new Mc()), im(table.rows[0]));',
'ident':'console.log(table.rows[0] === o.rows[0], (table as any) === o);',
'std':'console.log(structuredClone(o).name, Object.entries(table.rows[0]).length);'}
J=[]
for a,b in itertools.combinations(X,2): J.append((a,b))
for a in X: J.append((a,))
random.seed(3)
for i in range(40): J.append(tuple(random.sample(sorted(X),4)))
def one(j):
    d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); f=d+'/main.velt'; open(f,'w').write(B+'\n'.join(X[k] for k in j)+'\n')
    x=go(f,False); y=go(f,True); shutil.rmtree(d); return j,x,y
c=__import__('collections').Counter()
with cf.ThreadPoolExecutor(3) as ex:
    for j,x,y in ex.map(one,J):
        same=x[0]==y[0] and x[2]==y[2] and x[3]==y[3]; c[(x[0],same)]+=1; c['fewer']+=len(x[1])<len(y[1]); 
        for r in set(y[1])&set(LATE): c['R '+r]+=1
        if not same: print(j,x[0],y[0],x[1],y[1],x[3][:400],'###',y[3][:400],flush=True)
print('END',c)
