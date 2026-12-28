import subprocess,os,re
D='/home/user/b9'; e={'HOME':D+'/coldh/vir-tl0','PATH':os.environ['PATH'],'TMPDIR':D+'/tmp','VELT_STD':D+'/rel/std','VELT_SEMA_TIMINGS':'1','STEP0_MOST':'3','STEP0_DIR':D+'/st0/big'}
o=open(D+'/st0/log-big.txt','w'); p=subprocess.Popen([D+'/relt/release/deps/veltc-15654d598b63c5af','--ignored','--exact','--nocapture','dev::swap::warm_tests::step0::step0'],cwd=D+'/rel/crates/veltc',env=e,stdout=o,stderr=o)
_,st,ru=os.wait4(p.pid,0); print('exit',st,'peak MB',ru.ru_maxrss//1024)
t=open(D+'/st0/log-big.txt').read(); print([l[:110] for l in t.split('\n') if ': warm' in l or 'refused' in l])
last=t[t.rfind('kept: copy')-200:]
for l in last.split('\n'):
    m=re.search(r'([\d.]+) ms',l)
    if m and float(m[1])>12: print(l[:90])
