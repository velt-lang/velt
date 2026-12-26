import subprocess,os,time,threading,tempfile,sys,signal
velt,std,sup=sys.argv[1:4]
MAIN='''import {{ word }} from "{imp}";
function shown(): string {{ return word(); }}
async function main() {{ let last = ""; while (true) {{ const s = shown(); if (s !== last) console.log("shows " + s); last = s; await sleep(5); }} }}
'''
W=lambda s:f'export function word(): string {{ return "{s}"; }}\n'
def put(p,t,atomic=False):
    os.makedirs(os.path.dirname(p),exist_ok=True)
    if atomic: open(p+'.tmp','w').write(t); os.rename(p+'.tmp',p)
    else: open(p,'w').write(t)
def relink(target,at):
    os.symlink(target,at+'.new'); os.rename(at+'.new',at)
class Dev:
    def __init__(s,cwd,env={}):
        s.p=subprocess.Popen([velt,'dev','main.velt'],cwd=cwd,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,start_new_session=True,env={**os.environ,'VELT_STD':std,'VELT_SUPPORT_LIB':sup,**env}); s.l=[]
        threading.Thread(target=lambda:[s.l.append(x.rstrip()) for x in s.p.stdout],daemon=True).start()
    def see(s,what,t=40):
        e=time.time()+t
        while time.time()<e:
            if 'shows '+what in s.l: return True
            time.sleep(.01)
        return False
    def step(s,name,act,want,t=15):
        n=len(s.l); act(); ok=s.see(want,t); time.sleep(1.2)
        r=[x for x in s.l[n:] if x.startswith('velt dev: ')]
        print(f'  {name}: {"seen" if ok else "NOT SEEN"}; {len(r)} reloads: {[x[10:60] for x in r]}',flush=True)
    def end(s): os.killpg(s.p.pid,signal.SIGTERM); s.p.wait()
for env in ({},{'VELT_DEV_POLL':'1'}):
    print('env',env)
    d=tempfile.mkdtemp(); j=lambda *a:os.path.join(d,*a)
    put(j('real/word.velt'),W('a')); put(j('other/word.velt'),W('z')); os.makedirs(j('app')); os.symlink('../real',j('app/libs')); put(j('app/main.velt'),MAIN.format(imp='./libs/word'))
    v=Dev(j('app'),env); print(' directory link; start',v.see('a',90)); time.sleep(1)
    v.step('save behind it',lambda:put(j('real/word.velt'),W('b')),'b')
    v.step('atomic save behind it',lambda:put(j('real/word.velt'),W('c'),True),'c')
    v.step('directory link leads elsewhere',lambda:relink('../other',j('app/libs')),'z')
    v.step('then a save there',lambda:put(j('other/word.velt'),W('y')),'y')
    v.end()
    d=tempfile.mkdtemp()
    put(j('real/word.velt'),W('a')); put(j('real/two.velt'),W('t')); os.makedirs(j('app')); os.symlink('../real/word.velt',j('app/word.velt')); put(j('app/main.velt'),MAIN.format(imp='./word'))
    v=Dev(j('app'),env); print(' file link; start',v.see('a',90)); time.sleep(1)
    v.step('save',lambda:put(j('real/word.velt'),W('b')),'b')
    v.step('atomic save',lambda:put(j('real/word.velt'),W('c'),True),'c')
    v.step('link leads elsewhere',lambda:relink('../real/two.velt',j('app/word.velt')),'t')
    v.step('a save there',lambda:put(j('real/two.velt'),W('u')),'u')
    v.step('gone and back',lambda:(os.remove(j('real/two.velt')),time.sleep(.5),put(j('real/two.velt'),W('w'))),'w')
    v.step('saved through the link',lambda:put(j('app/word.velt'),W('x')),'x')
    v.end()
    d=tempfile.mkdtemp()
    pk=lambda n,m='':f'import type {{ Package }} from "velt/package";\nexport const pkg: Package = {{ name: "{n}", version: "0.1.0"{m} }};\n'
    put(j('kit/package.velt'),pk('kit')); put(j('kit/src/lib.velt'),W('a')); os.makedirs(j('app/deps')); os.symlink('../../kit',j('app/deps/kit')); put(j('app/package.velt'),pk('app',', dependencies: { kit: { path: "deps/kit" } }')); put(j('app/main.velt'),MAIN.format(imp='kit'))
    v=Dev(j('app'),env); print(' linked package; start',v.see('a',90)); time.sleep(1)
    v.step('save in it',lambda:put(j('kit/src/lib.velt'),W('b')),'b')
    v.step('atomic',lambda:put(j('kit/src/lib.velt'),W('c'),True),'c')
    v.end()
