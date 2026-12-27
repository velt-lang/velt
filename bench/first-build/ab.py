"""ab.py <rounds> <programs>: base and head, each with its own warmed home and warm-up programs, a program's first build and the edit after it; rounds in turn (base twice: the noise)"""
import sys; A0=sys.argv[1:]; sys.argv=['x','0','hello','hello']; exec(open('/home/user/b/s1/step1.py').read().split("if __name__")[0])
import hashlib; A=A0; SH=T+'/share/velt/warm/server/src/http.velt'; B0='/home/user/b/'
SRCW={'base':D+'/http_old.velt','head':D+'/http_new.velt'}; COMP={'base':B0+'base/velt','head':B0+'head/velt','base2':B0+'base/velt'}; WARM={c:D+'/warm-ab-'+c for c in ('base','head')}
def side(c):
    global V,WH
    V=COMP[c]; WH=WARM[c[:4]]; shutil.copy(SRCW[c[:4]],SH)
def warm():
    for c in ('base','head'):
        side(c)
        if not os.path.isdir(WH):
            shutil.rmtree(H,ignore_errors=True); os.makedirs(H); t=time.time(); q=subprocess.run([V,'cache','warm'],env=env(),capture_output=True,text=True); w=time.time()-t; settle(); print('warm',c,q.returncode,round(w,1),'s'); assert q.returncode==0,q.stderr[-900:]; os.rename(H,WH)
if __name__=='__main__':
    warm(); rows={}
    for p in A[1].split(','):
        SRC={p:open(f'{T}/examples/{p}.velt').read()}; R={}
        for c in ('base','head'):
            side(c); fresh(); _,o=build(p,'prof',True); size=os.path.getsize(f'{D}/out-{os.path.basename(p)}'); _,o2=build(p,'edit',True); R[c]=(passes(o),passes(o2),size); open(f'{D}/ab-{os.path.basename(p)}-{c}.txt','w').write(o)
        cs=['base','base2','head']; Wl={c:[] for c in cs}; We={c:[] for c in cs}
        for n in range(int(A[0])):
            for c in cs[n%3:]+cs[:n%3]: side(c); fresh(); Wl[c].append(build(p,f'r{n}')[0]); We[c].append(build(p,f'e{n}')[0])
        m=lambda x:round(st.median(x)) if x else 0
        for c in ('base','head'): print(f'{p:13} {c} passes {R[c][0]} edit {R[c][1]} size {R[c][2]}')
        print(f'{p:13} first ms base {m(Wl["base"])}/{m(Wl["base2"])} head {m(Wl["head"])} | edit base {m(We["base"])}/{m(We["base2"])} head {m(We["head"])}',flush=True)
