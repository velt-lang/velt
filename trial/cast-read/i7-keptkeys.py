from pathlib import Path
import os,subprocess as sp,sys
D = Path.home() / 'velt-build/cast-read'
W = D / 'words1230/keys'
W.mkdir(exist_ok=True)
os.chdir(W)
N=Path.home()/'.local/share/mise/installs/node/22.23.5/bin/node'
T=Path.home()/'.npm/_npx/5abcb55351612887/node_modules/typescript/bin/tsc'
def invoke(name,args,suffix,secs=90):
    with open(name+'.'+suffix,'wb') as out, open(name+'.'+suffix+'.err','wb') as err:
        return sp.run(['setsid','-w','timeout','-k','5',str(secs),*args],stdout=out,stderr=err).returncode
if sys.argv[1]=='node':
    for k in ('Set', 'Map'):
        base = k+'<string, T>' if k == 'Map' else k+'<T>'
        call = 'set("ab", 4)' if k=='Map' else 'add(4)'
        for tag,test in [
          ('keys','console.log(Object.keys(a).join(","));'),
          ('loop','for (const k in a) console.log(k);'),
          ('entries','console.log(Object.entries(a));'),
          ('values','console.log(Object.values(a));'),
          ('spread','console.log({ ...a });'),
          ('json','console.log(JSON.stringify(a));'),
          ('print','console.log(a);')
        ]:
            for shape,v in [('own','new Kept<number>()'),('child','new Sub()'),('wide', 'new Sub()'),('dynamic','new Sub()')]:
                n=k+'-'+tag+'-'+shape
                head='class Kept<T> extends '+base+' { last: T | undefined; tag = "tag"; }\n'
                if shape!='own': head+='class Sub extends Kept<number> { extra = 8; }\n'
                annot={'dynamic':': any','wide':': Kept<number>'}.get(shape,'')
                src=head+'const a'+annot+' = '+v+';\na.'+call+';\na.last = 7;\n'+test+'\n'
                Path(n+'.velt').write_text(src)
                Path(n+'.mts').write_text(src)
    names=sorted(p.stem for p in Path('.').glob('*.mts'))
    assert not invoke('all',[N,T,'--strict','--target','es2022','--noEmit','--skipLibCheck',*(n+'.mts' for n in names)],'tsc')
    for n in names:
        assert not invoke(n,[N,'--experimental-strip-types',n+'.mts'],'want')
        print(n,Path(n+'.want').read_text().splitlines())
else:
    side=sys.argv[1]
    B=D/'words1230/met/base' if side=='base' else W/side
    v=B/'velt'
    os.environ.update(VELT_STD=str(B/'std'), VELT_HOME=str(W/(side+'-home')), VELT_PREBUILT_HOOKS='0', VELT_CACHE_WARM='off')
    for p in sorted(Path('.').glob('*.velt')):
        assert not (D.parent/'QUIET').exists()
        n=p.stem
        out=side+'-'+n
        if invoke(out,[v,'build',str(p),'-o',out+'.bin'],'build',160):
            err=Path(out+'.build.err').read_text()
            print(n,next((s for s in err.splitlines() if 'error:' in s),err[:160]),flush=True)
            continue
        r=invoke(out,['./'+out+'.bin'],'got',12)
        got=Path(out+'.got').read_text()
        print(n,'ok' if not r and got==Path(n+'.want').read_text() else (r,got[:88],Path(out+'.got.err').read_text()[:70]),flush=True)
