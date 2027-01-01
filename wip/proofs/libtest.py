"""The C host and the programs of crates/veltc/tests/library.rs, built for Android and run in a bionic root.
usage: libtest.py <velt> <tree> <arch> [--release]"""
import re,sys,os,subprocess,glob
velt,tree,arch=sys.argv[1:4]; rel='--release' in sys.argv; A='/home/user/aosp'; root=f'{A}/root-'+('arm64' if arch=='aarch64' else 'x86_64'); k='arm64' if arch=='aarch64' else 'x86'
t=open(f'{tree}/crates/veltc/tests/library.rs').read(); src={m.group(1):m.group(2) for m in re.finditer(r'const (\w+): &str = r#"(.*?)"#;',t,re.S)}
W=f'/home/user/build/libtest-{arch}'; os.makedirs(W,exist_ok=True); res=subprocess.run(['clang','-print-resource-dir'],capture_output=True,text=True).stdout.strip()
def w(p,s): os.makedirs(os.path.dirname(f'{W}/{p}') or W,exist_ok=True); open(f'{W}/{p}','w').write(s)
B=f'{A}/src/bionic/libc'; K=f'{os.path.dirname(os.path.dirname(velt))}/lib/targets/{arch}-linux-android'; lld=glob.glob('/root/.rustup/toolchains/1.99*/lib/rustlib/*/bin/rust-lld')[0]
w('host.c',src['HOST'])
subprocess.run(['clang',f'--target={arch}-linux-android29','-nostdinc','-isystem',res+'/include','-isystem',B+'/include','-isystem',f'{B}/kernel/uapi/asm-{k}','-isystem',B+'/kernel/uapi','-isystem',B+'/kernel/android/uapi','-O1','-fPIC','-c',f'{W}/host.c','-o',f'{W}/host.o'],check=True)
subprocess.run([lld,'-flavor','gnu','-pie','--dynamic-linker','/system/bin/linker64','-z','max-page-size=16384','-o',f'{root}/g/host_run',K+'/crt1.o',f'{W}/host.o',K+'/libc.so',K+'/libdl.so'],check=True)
pkg='import type { Package } from "velt/package";\n\nexport const pkg: Package = '
w('host/package.velt',pkg+'{ name: "host", version: "0.1.0", native: { c: {} } };\n'); w('host/src/lib.velt',src['HOST_LIB'])
w('app/package.velt',pkg+'{\n  name: "app",\n  version: "0.1.0",\n  allowNative: ["host"],\n  dependencies: { host: { path: "../host" } },\n};\n')
bad=0
def build(main):
    w('app/src/main.velt',src[main]); o=subprocess.run([velt,'build','--emit','lib','src/main.velt','--target',f'{arch}-linux-android','-o',f'{root}/g/libapp.so']+(['--release'] if rel else []),cwd=f'{W}/app',capture_output=True,text=True)
    if o.returncode: print('BUILD',main,o.stdout,o.stderr[:1500]); sys.exit(1)
def run(*a):
    o=subprocess.run(['/usr/bin/timeout','60','/usr/sbin/chroot',root]+(['/q'] if arch=='aarch64' else [])+['/g/host_run','/g/libapp.so',*a],capture_output=True,text=True,env={'VELT_THREADS':'4','VELT_DEBUG_ALLOC':'0' if rel else '1','TMPDIR':'/data/local/tmp'})
    return o.stdout+'\n'.join(l for l in o.stderr.split('\n') if 'linker' not in l),o.returncode
def check(name,got,code,lines,want):
    global bad
    miss=[l for l in lines if l not in got]; ok=not miss and code==want; bad+=not ok
    print(('ok   ' if ok else 'FAIL ')+name,'' if ok else f'exit {code} want {want}, missing {miss}\n{got[:900]}')
build('WAITS')
d=subprocess.run(['readelf','-rW',f'{root}/g/libapp.so'],capture_output=True,text=True).stdout; x=subprocess.run(['nm','-D','--defined-only',f'{root}/g/libapp.so'],capture_output=True,text=True).stdout
print('size',os.path.getsize(f'{root}/g/libapp.so'),'fixed offsets:',len(re.findall('TPOFF|TPREL',d)),'exports:',' '.join(l.split()[-1] for l in x.splitlines()))
L=['before -3','main begins','start 0, again 1','keep 4 9','main is done n3,n1,n2 3','elsewhere -2','end 0','counted 1, goes on 0','after: end -3, run -3, start 1']
for m in('wake','poll'): check('turns by '+m,*run(m),L,0)
for a in('early','elsewhere','late'): check('first thread alone: '+a,*run('wake',a),['panic: ','lib_keep'],101)
check('panic heard',*run('wake','panic'),['told: panic: from C at '],101)
build('BUSY')
for i in range(3): check('end stops every worker',*run('wake'),['end 0\ncounted 1, goes on 0\n'],0)
build('FAILS'); check('fault heard',*run('wake'),['told: Uncaught TypeError: nobody catches at '],1)
build('LONG')
for m in('wake','poll'): check('slices by '+m,*run(m,'slices'),['order abcabcabcabc\n','slices 1, for nothing 0\n'],0)
print('bad',bad); sys.exit(bad>0)
