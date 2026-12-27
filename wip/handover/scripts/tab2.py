import subprocess,os,sys
sys.argv=[sys.argv[0]]+sys.argv[1:]
src=open('/home/user/w/tab.py').read().split("V={")[0]; exec(src)
D='/tmp/claude-0/tab2/'
F={
 'whole':'const ps = [good(), FF()];',
 'unshift':'const ps = [good()]; ps.unshift(FF());',
 'index_set':'const ps = [good(), good()]; ps[1] = FF();',
 'splice':'const ps = [good()]; ps.splice(0, 0, FF());',
 'fill_fn':'const ps = [good()]; fill(ps);',
 'alias_push':'const ps = [good()]; const q = ps; q.push(FF());',
 'alias_before':'const q = [good()]; const ps = q; q.push(FF());',
 'concat':'const ps = [good()].concat([FF()]);',
 'map':'const ps = [1].map(() => FF()); ps.push(good());',
 'map_all':'const ps = [good, FF].map((f) => f());',
 'field_list':'const o = { ps: [good()] }; o.ps.push(FF()); const ps = o.ps;',
 'push_two':'const ps = [good()]; ps.push(good(), FF());',
 'closure_push':'const ps = [good()]; const add = () => { ps.push(FF()); }; add();',
 'foreach':'const ps = [good()]; [1].forEach(() => { ps.push(FF()); });',
 'reverse':'const ps = [good(), FF()].reverse();',
 'length0':'const ps = [good()]; ps.length = 1; ps.push(FF());',
 'let_list':'let ps = [good()]; ps = [good(), FF()];',
 'opt':'const ps = [good(), 1 > 0 ? FF() : good()];',
 'from':'const ps = Array.from([1], () => FF()); ps.push(good());',
 'slice':'const all = [good(), FF()]; const ps = all.slice();',
 'fill':'const ps = [good(), good()]; ps.fill(FF(), 1);',
 'destr':'const [p] = [FF()]; const ps = [good(), p];',
 'obj_destr':'const { p } = { p: FF() }; const ps = [good(), p];',
 'nested':'const pss = [[good(), FF()]]; const ps = pss[0];',
 'await_let':'const mk = async (): Promise<Promise<void>[]> => [good(), FF()]; const ps = await mk();',
}
H={
 'h_param':'await run(() => HH);',
 'h_captured':'const h = () => HH; const go = async (): Promise<void> => { try { await Promise.all([late(), good().then(h)]); } catch (e) {} }; await go(); const p = good();',
 'h_const':'const h = () => HH; const p = good().then(h);',
 'h_let':'let h = () => {}; h = () => HH; const p = good().then(h);',
 'h_field':'const o = { h: () => HH }; const p = good().then(o.h);',
 'h_fn':'const p = good().then(hand);',
 'h_catch':'const p = bad().catch(() => HH);',
 'h_finally':'const h = () => HH; const p = good().finally(h);',
 'h_async':'const p = good().then(async () => HH);',
 'h_second':'const p = bad().then(() => {}, () => HH);',
 'h_promise':'const p = good().then(() => FF());',
 'h_list':'const hs = [() => HH]; const p = good().then(hs[0]);',
 'h_cond':'const p = good().then(1 > 0 ? () => HH : () => {});',
 'obj_param':'await list({ ps: [good(), FF()] });',
 'list_param':'await given([good(), FF()]);',
 'set':'const st = new Set<Promise<void>>(); st.add(FF()); const ps = [...st];',
 'map_list':'const m = new Map<string, Promise<void>[]>(); m.set("a", [FF()]); const ps = m.get("a")!;',
 'class_list':'const l = new Lists(); l.ps.push(FF()); const ps = l.ps;',
 'unshift_param':'await ups([good()]);',
}
def hh(f): return '{ if (state !== "zz") throw new Error("h"); }' if f=='bad' else '{ }'
F.update(H)
V={'main':('/home/user/w/target-m/debug/velt','/home/user/branches/mainw/std'),'ours':(sys.argv[1],sys.argv[2])}
exec(open('/home/user/w/tab.py').read().split("def check")[1].join(['def check','']).split('from concurrent')[0])
from concurrent.futures import ThreadPoolExecutor
def prog2(form,f,comb,inside):
    b=F[form].replace('=> HH','=> '+hh(f)).replace('FF',f); h=HEAD.replace('FN',f)+f'function fill(ps: Promise<void>[]): void {{ ps.push({f}()); }}\n'
    helpers={}
    helpers['hand']=f'function hand(): void {hh(f)}\n'
    helpers['run']='async function run(h: () => void): Promise<void> { try { await Promise.all([late(), good().then(h)]); } catch (e) {} }\n'
    helpers['list']='async function list(o: { ps: Promise<void>[] }): Promise<void> { try { await Promise.all([late(), ...o.ps]); } catch (e) {} }\n'
    helpers['given']='async function given(ps: Promise<void>[]): Promise<void> { try { await Promise.all([late(), ...ps]); } catch (e) {} }\n'
    helpers['ups']=f'async function ups(ps: Promise<void>[]): Promise<void> {{ ps.unshift({f}()); try {{ await Promise.all([late(), ...ps]); }} catch (e) {{}} }}\n'
    helpers['Lists']='class Lists { ps: Promise<void>[] = []; }\n'
    need={'h_fn':'hand','h_param':'run','obj_param':'list','list_param':'given','unshift_param':'ups','class_list':'Lists'}.get(form)
    h=HEAD.replace('FN',f)+(helpers[need] if need else '')+(f'function fill(ps: Promise<void>[]): void {{ ps.push({f}()); }}\n' if form=='fill_fn' else '')
    call=f'await Promise.{comb}([late(), ...ps]);' if form not in H else f'await Promise.{comb}([late(), p]);'
    if form in('h_param','h_captured','obj_param','list_param','unshift_param'): call=''
    elif form in('set','map_list','class_list'): call='await Promise.all([late(), ...ps]);'
    m=f'try {{ {b} {call} }} catch (e) {{}}' if inside else f'{b} try {{ {call} }} catch (e) {{}}'
    return h+'async function main() {\n  '+m+'''
  const inst = installOnWorkers((k: string): string => `${state} ${k}`);
  await slow(); await slow();
  console.log(await inst.spawnOn(0, async (f: (k: string) => string): Promise<string> => f("k")));
}
await main();
'''
jobs=[(fo,f,c,i) for fo in F for f in('bad','good') for c in('all',) for i in(False,True)]
def one(j):
    p=D+'_'.join(map(str,j))+'.velt'; open(p,'w').write(prog2(*j)); return j,check('main',p),check('ours',p)
n=d=0
with ThreadPoolExecutor(3) as ex:
    for j,a,b in ex.map(one,jobs):
        n+=1; print('ALL',*j,a,b) if os.environ.get('SHOW') else None
        if a!=b or a.startswith('OTHER'): d+=1; print(*j,'| main',a,'| ours',b,flush=True)
print(n,d)
