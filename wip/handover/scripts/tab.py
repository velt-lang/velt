import subprocess,os,sys,itertools
D='/tmp/claude-0/tab/'
HEAD='''import { installOnWorkers } from "velt/task";
let state = "a";
async function slow(): Promise<void> { await Promise.resolve(); await Promise.resolve(); }
async function late(): Promise<void> { await slow(); state = "b"; }
async function bad(): Promise<void> { throw new Error("no"); }
async function good(): Promise<void> { await slow(); }
async function caught(): Promise<void> { try { await FN(); } catch (e) {} }
class Box { p: Promise<void>; constructor(p: Promise<void>) { this.p = p; } }
'''
# before, args of the combinator
def forms(f):
    return {
     'direct':('',f'late(), {f}()'),
     'const':(f'const p = {f}();','late(), p'),
     'const_first':(f'const p = {f}();','p, late()'),
     'let_twice':(f'let p = good(); p = {f}();','late(), p'),
     'field':(f'const b = new Box({f}());','late(), b.p'),
     'object':(f'const o = {{ p: {f}() }};','late(), o.p'),
     'spread':(f'const ps = [{f}()];','...ps, late()'),
     'elem':(f'const ps = [{f}()];','late(), ps[0]'),
     'then':(f'const p = {f}().then(() => {{}});','late(), p'),
     'catch':(f'const p = {f}().catch(() => {{}});','late(), p'),
     'then_in':('',f'late(), {f}().then(() => {{}})'),
     'catch_in':('',f'late(), {f}().catch(() => {{}})'),
     'inner_catch':(f'const p = caught();','late(), p'),
     'list_const':(f'const ps = [late(), {f}()];',None),
     'pushed':(f'const ps: Promise<void>[] = []; for (let i = 0; i < 2; i++) ps.push({f}()); ps.push(late());',None),
     'param':(None,'late(), p'),
     'param_list':(None,None),
     'map':(f'const m = new Map<string, Promise<void>>(); m.set("p", {f}());','late(), m.get("p")!'),
     'alias':(f'const q = {f}(); const p = q;','late(), p'),
     'then_throws':('const p = good().then(() => { if (state === "HIT") throw new Error("x"); });','late(), p'),
     'finally':(f'const p = {f}().finally(() => {{}});','late(), p'),
     'let_closure':(f'let p = good(); const set = () => {{ p = {f}(); }}; set();','late(), p'),
     'two_hops':(None,None),
     'param_arrow':(None,None),
     'param_def':(None,None),
     'captured':(None,None),
     'method':(None,None),
     'await_const':(f'const p = {f}();','AWAIT'),
    }
def prog(comb,form,f,inside):
    before,args=forms(f)[form]
    call=f'await Promise.{comb}([{args}]);' if args not in (None,'AWAIT') else f'await Promise.{comb}(ps);'
    if args=='AWAIT': call='const q = late(); await p; await q;'
    h=HEAD.replace('FN',f)
    if form=='param':
        main=f'await go({f}());'; h+=f'async function go(p: Promise<void>): Promise<void> {{ try {{ {call} }} catch (e) {{}} }}\n'
    elif form=='two_hops':
        main=f'await via({f}());'; h+=f'async function go(p: Promise<void>): Promise<void> {{ try {{ await Promise.{comb}([late(), p]); }} catch (e) {{}} }}\nasync function via(p: Promise<void>): Promise<void> {{ await go(p); }}\n'
    elif form=='param_arrow': main=f'const go = async (p: Promise<void>): Promise<void> => {{ try {{ await Promise.{comb}([late(), p]); }} catch (e) {{}} }}; await go({f}());'
    elif form=='param_def': main='await go();'; h+=f'async function go(p: Promise<void> = {f}()): Promise<void> {{ try {{ await Promise.{comb}([late(), p]); }} catch (e) {{}} }}\n'
    elif form=='captured': main=f'const p = {f}(); const go = async (): Promise<void> => {{ try {{ await Promise.{comb}([late(), p]); }} catch (e) {{}} }}; await go();'
    elif form=='method': main=f'await new Goes().go({f}());'; h+=f'class Goes {{ async go(p: Promise<void>): Promise<void> {{ try {{ await Promise.{comb}([late(), p]); }} catch (e) {{}} }} }}\n'
    elif form=='param_list':
        main=f'await go([late(), {f}()]);'; h+=f'async function go(ps: Promise<void>[]): Promise<void> {{ try {{ {call} }} catch (e) {{}} }}\n'
    elif inside: main=f'try {{ {before} {call} }} catch (e) {{}}'
    else: main=f'{before} try {{ {call} }} catch (e) {{}}'
    return h+'async function main() {\n  '+main+'''
  const inst = installOnWorkers((k: string): string => `${state} ${k}`);
  await slow(); await slow();
  console.log(await inst.spawnOn(0, async (f: (k: string) => string): Promise<string> => f("k")));
}
await main();
'''
V={'main':('/home/user/w/target-m/debug/velt','/home/user/branches/mainw/std'),'ours':(sys.argv[1],sys.argv[2])}
def check(v,p):
    e=dict(os.environ,VELT_STD=V[v][1],VELT_BUILD_CACHE='off',VELT_BUILD_STAMP='off')
    r=subprocess.run([V[v][0],'check',p],env=e,capture_output=True,text=True,timeout=120); o=r.stdout+r.stderr
    if r.returncode==0: return 'ok'
    return 'refused' if 'changes after the handler is installed' in o else 'OTHER '+next((l for l in o.split('\n') if 'error' in l),'?')[:120]
from concurrent.futures import ThreadPoolExecutor
jobs=[(c,fo,f,i) for c in ('all','race','any','allSettled') for fo in forms('x') for f in ('bad','good') for i in (False,True) if not(fo in('param','param_list','direct','then_in','catch_in','two_hops','param_arrow','param_def','captured','method') and i) and not (fo=='await_const' and c!='all')]
def one(j):
    p=D+'_'.join(map(str,j))+'.velt'; open(p,'w').write(prog(*j)); return j,check('main',p),check('ours',p)
n=d=0
with ThreadPoolExecutor(3) as ex:
    for j,a,b in ex.map(one,jobs):
        n+=1
        if a!=b: d+=1; print('DIFF',*j,'| main',a,'| ours',b,flush=True)
print(n,'programs',d,'differ')
