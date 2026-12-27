"""time1.py <rounds> <program=start,...>...: first-build ms, the starts of a program taken in turn (none twice: the noise)"""
import sys; A=sys.argv[1:]; sys.argv=['x','0','hello','hello']; exec(open('/home/user/b/s1/step1.py').read().split("if __name__")[0])
for a in A[1:]:
    p,hs=a.split('='); hs=['none','none2']+hs.split(','); W={h:[] for h in hs}; SRC={p:open(f'{T}/examples/{p}.velt').read()}
    for n in range(int(A[0])):
        for h in hs[n%len(hs):]+hs[:n%len(hs)]:
            fresh(); c=glob.glob(H+'/.velt/build-cache/v*/counted')[0]
            if not h.startswith('none'): shutil.rmtree(c); shutil.copytree(f'{D}/counted-{p}-from-{h}',c)
            W[h].append(build(p,f'r{n}{h}')[0])
    for h in hs: print(f'{p:13} {h:13} median {st.median(W[h]):6.0f} best {min(W[h]):6.0f} worst {max(W[h]):6.0f}',flush=True)
