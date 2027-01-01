from pathlib import Path
import subprocess as sp
import os, sys
D = Path.home() / 'velt-build/cast-read'
B = D / 'words1230/met'
v = B / 'base/velt'
N = Path.home() / '.local/share/mise/installs/node/22.23.5/bin/node'
T = Path.home() / '.npm/_npx/5abcb55351612887/node_modules/typescript/bin/tsc'
W = D / 'words1230/kept'
W.mkdir(exist_ok=True)
os.chdir(W)
os.environ.update(VELT_STD=str(B/'base/std'), VELT_HOME=str(W/'home'), VELT_PREBUILT_HOOKS='0', VELT_CACHE_WARM='off')
def invoke(name, args, suffix, secs=40):
    with open(name+'.'+suffix,'wb') as out, open(name+'.'+suffix+'.err','wb') as err:
        return sp.run(['setsid','-w','timeout','-k','5',str(secs),*args],stdout=out,stderr=err).returncode
def source(name,code):
    Path(name+'.velt').write_text(code)
    Path(name+'.mts').write_text(code)
def prepare():
    for k in ('Set', 'Map', 'Array'):
        base = k+'<string, T>' if k == 'Map' else k+'<T>'
        v = 'size' if k != 'Array' else 'length'
        meth = dict(Set='add', Map='set', Array='push')[k]
        x = '"k", ' if k=='Map' else ''
        arg = '[["a", 9]]' if k=='Map' else '9, 8' if k=='Array' else '[9]'
        read = dict(Set='a.has(7)',Map='a.get("k")',Array='a[0]')[k]
        for tag,decl,calls in [
            ('empty', '', 'const a = new Kept<number>(); console.log(a.'+v+');'),
            ('field','last: T | undefined;', 'const a = new Kept<number>(); console.log(a.last); a.last = 7; console.log(a.last);'),
            ('own','last: T | undefined; put(x: T): void { this.last = x; this.'+meth+'('+x+'x); }', 'const a = new Kept<number>(); a.put(7); console.log(a.last, a.'+v+', '+read+');'),
            ('init','last: T | undefined;', 'const a = new Kept<number>('+arg+'); a.'+meth+'('+x+'7); console.log(a.last, a.'+v+', '+read+');'),
            ('erase','last: T | undefined;', 'const a = new Kept<number>(); const b: '+base.replace('T>', 'number>')+' = a; b.'+meth+'('+x+'7); console.log(a.'+v+', '+read+', b instanceof Kept);'),
            ('any','last: T | undefined;', 'const a: any = new Kept<number>(); a.'+meth+'('+x+'7); a.last = 11; console.log(a.last, a.'+v+', '+read+', a instanceof '+k+');'),
            ('sub','last: T | undefined;', 'class Words extends Kept<string> {}\nconst a = new Words(); a.last = "ok"; a.'+meth+'('+x+'a.last); console.log(a.last, a.'+v+');'),
            ('ctor','last: T | undefined; constructor(x: T) { super(); this.last = x; this.'+meth+'('+x+'x); }', 'const a = new Kept<number>(7); console.log(a.last, a.'+v+', '+read+');'),
            ('override','last: T | undefined; '+dict(Set='add(x: T): this { this.last = x; return super.add(x); }',Map='set(k: string, x: T): this { this.last = x; return super.set(k, x); }', Array='push(x: T): number { this.last = x; return super.push(x); }')[k], 'const a = new Kept<number>(); a.'+meth+'('+x+'7); console.log(a.last, a.'+v+', '+read+');'),
            ('keys','last: T | undefined;', 'const a = new Kept<number>(); console.log(Object.keys(a).join(",")); a.last = 4; console.log(Object.keys(a).join(","));'),
        ]:
            source(k+'-'+tag,'class Kept<T> extends '+base+' { '+decl+' }\n'+calls+'\n')
    source('Array-number','class L extends Array<number> {}\nconst a = new L(); a.push(2); console.log(a[0], a.length);\n')
if sys.argv[1]=='node':
    prepare()
    names=sorted(p.stem for p in Path('.').glob('*.mts'))
    assert not invoke('all',[N,T,'--strict','--target','es2022','--noEmit','--skipLibCheck',*(n+'.mts' for n in names)],'tsc')
    for n in names:
        assert not invoke(n,[N,'--experimental-strip-types',n+'.mts'],'want')
        print(n,Path(n+'.want').read_text().splitlines())
else:
    for p in sorted(Path('.').glob('*.velt')):
        assert not (D.parent/'QUIET').exists()
        n=p.stem
        if invoke(n,[v,'build',str(p),'-o',n+'.bin'],'build',160):
            err=Path(n+'.build.err').read_text()
            print(n,next((s for s in err.splitlines() if 'error:' in s),err[:160]),flush=True)
            continue
        r=invoke(n,['./'+n+'.bin'],'got',12)
        got=Path(n+'.got').read_text()
        print(n,'ok' if not r and got==Path(n+'.want').read_text() else (r,got.splitlines(),Path(n+'.got.err').read_text()[:100]),flush=True)
