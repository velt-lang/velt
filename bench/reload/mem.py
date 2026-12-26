import subprocess,sys,os,time,re,threading,tempfile
velt,std,sup=sys.argv[1:4]
def run(lines,saves,at):
    d=tempfile.mkdtemp(); f=d+'/main.velt'
    body=''.join(f'  if (k === {i}) s += "v{i}" + k * {i};\n' for i in range(lines))
    src=lambda n:f'''function shown(k: number): string {{
  let s = "n{10000+n}";
{body}  return s;
}}
async function main() {{ let last = ""; while (true) {{ const s = shown(-1); if (s !== last) console.log("shows " + s); last = s; await sleep(1); }} }}
'''
    open(f,'w').write(src(0))
    p=subprocess.Popen([velt,'dev','main.velt'],cwd=d,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,start_new_session=True,env={**os.environ,'VELT_STD':std,'VELT_SUPPORT_LIB':sup})
    seen=[]; threading.Thread(target=lambda:[seen.append(l) for l in p.stdout],daemon=True).start()
    def rss():
        k=open(f'/proc/{p.pid}/task/{p.pid}/children').read().split()
        return [int(re.search(r'VmRSS:\s+(\d+)',open(f'/proc/{x}/status').read())[1])//1024 for x in k]
    def wait(n):
        e=time.time()+90
        while time.time()<e:
            if any(f'n{10000+n}' in l for l in seen[-400:]): return
            time.sleep(.003)
        raise SystemExit(('no',n,seen[-3:]))
    wait(0); time.sleep(2); out=[(0,rss())]
    for n in range(1,saves+1):
        open(f+'.t','w').write(src(n)); os.rename(f+'.t',f); wait(n)
        if n in at: time.sleep(.3); out.append((n,rss()))
    r=[l.strip()[:90] for l in seen if 'restarted' in l]
    print(lines,'lines:',out,'restarts',len(r),r[:1],flush=True); os.killpg(p.pid,15); p.wait()
run(int(sys.argv[4]),int(sys.argv[5]),tuple(map(int,sys.argv[6].split(","))))
