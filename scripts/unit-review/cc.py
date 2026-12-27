import os,sys,subprocess as sp,time,concurrent.futures as cf
C=sys.argv[1]; W='RVDIR/w/cc'
CALLS={ # expression, import
'log':('console.log("a")',''),'err':('console.error("a", 1)',''),'random':('Math.random()',''),'perf':('performance.now()',''),'date':('new Date().getTime()',''),'datestr':('new Date(0).toLocaleString()',''),
'json':('JSON.stringify({ a: 1 })',''),'parse':('JSON.parse<number>("1")',''),'parseAny':('(JSON.parse("[1]") as any)[0]',''),'uuid':('crypto.randomUUID()',''),'env':('process.env["A"]',''),'argv':('process.argv.length',''),'cwd':('process.cwd()',''),'mem':('process.memoryUsage().rss',''),'exit':('process.exitCode = 2',''),
'timeout':('setTimeout(() => {}, 1)',''),'clear':('clearTimeout(setTimeout(() => {}, 1))',''),'micro':('queueMicrotask(() => {})',''),'imm':('setImmediate(() => {})',''),'next':('process.nextTick(() => {})',''),
'sleep':('spawn(sleep(1))',''),'regex':('/a(b)/.exec("ab")?.[1]',''),'replace':('"aa".replace(/a/g, (m) => m + "b")',''),'split':('"a,b".split(",").map((x) => x.trim())',''),'fixed':('(1.5).toFixed(2) + (1e21).toString()',''),'locale':('(1234.5).toLocaleString()',''),'intl':('new Intl.NumberFormat("en").format(1)',''),
'sort':('[3, 1].sort((a, b) => a - b)',''),'sym':('Symbol.for("a").toString()',''),'symn':('String(Symbol("b"))',''),'clone':('structuredClone({ a: [1] })',''),'enc':('new TextEncoder().encode("a").length',''),'dec':('new TextDecoder().decode(new Uint8Array([65]))',''),'b64':('btoa("a") + atob("YQ==")',''),'url':('new URL("http://a/b?c=1").searchParams.get("c")',''),'uri':('encodeURIComponent("a b") + decodeURI("%20")',''),
'map':('new Map([["a", 1]]).get("a")',''),'weak':('new WeakMap<object, number>().has({})',''),'fs':('existsSync("a")','import { existsSync } from "velt/fs";\n'),'read':('readFileSync("a", "utf8")','import { readFileSync } from "velt/fs";\n'),'path':('join("a", "b")','import { join } from "velt/path";\n'),'os':('cpus().length','import { cpus } from "velt/os";\n'),'hash':('createHash("sha256").update("a").digest("hex")','import { createHash } from "velt/crypto";\n'),
'ev':('new EventEmitter().emit("a")','import { EventEmitter } from "velt/events";\n'),'abort':('new AbortController().abort()',''),'evt':('new EventTarget().dispatchEvent(new Event("a"))',''),'chan':('new Channel<number>(1).trySend(1)',''),'err2':('new Error("a").stack',''),'throwit':('(() => { throw new RangeError("x"); })()',''),'big':('10n ** 20n + BigInt("3")',''),'fetch':('spawn(fetch("http://127.0.0.1:1").catch(() => null))',''),'gen':('[...(function* () { yield 1; })()]',''),'fnprop':('((console.log as any).k = 1)',''),'num':('Number("0x10") + parseInt("1") + parseFloat("1.5")',''),'typed':('new Float32Array([1]).map((x) => x + 1)',''),'dv':('new DataView(new ArrayBuffer(8)).getInt8(0)',''),'locale2':('"a".localeCompare("b")',''),'norm':('"a".normalize("NFD").toUpperCase()',''),'colt':('console.table([{ a: 1 }])',''),'time':('console.time("a")',''),'count':('console.count("a")',''),'sig':('process.on("SIGINT", () => {})',''),
}
H='import { CallbackContext, CFunction, export as exported, NativeCallback, Ptr } from "velt/ffi";\ntype Each = (ctx: CallbackContext) => void;\ndeclare c("c") function atexit(f: CFunction<() => void>): i32;\n'
PK='import type { Package } from "velt/package";\n\nexport const pkg: Package = {\n  name: "c-cb",\n  version: "0.1.0",\n  native: { c: { c: { unchecked: true } } },\n};\n'
def progs(k):
    x,i=CALLS[k]
    yield 'cfn',i+H+f'function inner(): void {{\n  {x};\n}}\nfunction cb(): void {{\n  inner();\n}}\nfunction main() {{\n  // SAFETY: C calls it once.\n  console.log(unsafe {{ atexit(cb) }});\n}}\n'
    yield 'exp',i+H+f'@exported("mine") function mine(): i32 {{\n  {x};\n  return 1;\n}}\nfunction main() {{}}\n'
    yield 'nat',i+H+f'function main() {{\n  const cb = new NativeCallback<Each>(\n    () => {{\n      {x};\n    }},\n    {{ thread: "any" }},\n  );\n  console.log(cb);\n}}\n'
    yield 'exptry',i+H+f'function inner(): number {{\n  try {{\n    {x};\n  }} catch (e) {{\n    return String(e).length;\n  }}\n  return 1;\n}}\n@exported("mine") function mine(): i32 {{\n  return inner() as i32;\n}}\nfunction main() {{}}\n'
    yield 'with',i+H+f'const c: CFunction<() => void> | null = null;\nfunction main() {{\n  const m = new Mutex<number>(1);\n  m.with((v) => {{\n    {x};\n  }});\n  try {{\n    {x};\n  }} catch (e) {{\n    const t: Error = e;\n    console.log(t.message);\n  }}\n}}\n'
    yield 'mutate',i+H+f'let kept: number[] = [];\nfunction cb(): void {{\n  kept.push(1);\n  {x};\n}}\nfunction main() {{\n  const xs = kept;\n  // SAFETY: C calls it once.\n  console.log(unsafe {{ atexit(cb) }});\n  for (const y of xs) {{\n    {x};\n  }}\n}}\n'
def check(f,known,units):
    e=dict(os.environ,VELT_STD=W+'/T/std',VELT_HOME=W+'/T/home',VELT_STD_KNOWN_TRACE='1',VELT_SUPPORT_LIB=C+'/libvelt_support.a',VELT_BUILD_CACHE=W+'/T/cache',VELT_UNITS='2' if units else 'off',VELT_UNITS_MAKE='1',VELT_UNITS_DISK=W+'/units'); 
    if not known: e['VELT_STD_KNOWN']='off'
    t=time.time(); r=sp.run([C+'/velt','check','main.velt'],cwd=os.path.dirname(f),env=e,capture_output=True,text=True,errors='replace',timeout=200)
    tr=[l for l in r.stderr.split('\n') if 'known' in l and l.startswith('velt')]; T[(known,tr[0][:70] if tr else '')]=T.get((known,tr[0][:70] if tr else ''),0)+1
    return r.returncode,r.stdout+'\n'.join(l for l in r.stderr.split('\n') if not l.startswith('velt-units') and l not in tr)
os.makedirs(W+'/p',exist_ok=True); jobs=[]; T={}
for k in CALLS:
    for n,s in progs(k): os.makedirs(f'{W}/q/{k}_{n}',exist_ok=True); f=f'{W}/q/{k}_{n}/main.velt'; open(f,'w').write(s); open(f'{W}/q/{k}_{n}/package.velt','w').write(PK); jobs.append((k,n,f))
def one(j):
    a=check(j[2],True,False); b=check(j[2],False,False); return j,a,b
bad=0; codes={}
with cf.ThreadPoolExecutor(3) as ex:
    for j,a,b in ex.map(one,jobs):
        codes[(j[1],a[0],'module state' in a[1])]=codes.get((j[1],a[0],'module state' in a[1]),0)+1
        if a!=b: bad+=1; print('DIFF',j[:2],a[0],b[0],repr(a[1][:250]),'<<>>',repr(b[1][:250]),flush=True)
print(T); print(len(jobs),'programs, differ',bad); [print(k,v) for k,v in sorted(codes.items())]
