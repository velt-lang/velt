import sys,subprocess,time
sys.argv,a=['rows.py'],sys.argv; sys.path.insert(0,'/root/r'); import rows as r
s=a[1]; q,p=r.start(s,'bench',3); L=subprocess.Popen(['taskset','-c','3',r.R+'/load/wsrate',str(p),'1000','4','110000'],stdout=subprocess.DEVNULL); time.sleep(.7)
subprocess.run([r.R+'/perf','record','-e','cpu-clock','-F','1999','-g','-o',f'/root/r/w-{s}.data','-p',str(q.pid),'--','sleep','2.5'],capture_output=True); L.wait(); r.stop(q)
print(s); print('\n'.join(l for l in subprocess.run([r.R+'/perf','report','-i',f'/root/r/w-{s}.data','--no-children','--stdio','-g','none','--sort','dso,symbol','--percent-limit','1'],capture_output=True,text=True).stdout.split('\n') if l and l[0]!='#')[:2600])
print('\n'.join(l for l in subprocess.run([r.R+'/perf','report','-i',f'/root/r/w-{s}.data','--no-children','--stdio','-g','none','--sort','dso'],capture_output=True,text=True).stdout.split('\n') if l and l[0]!='#')[:400])
