import re,glob,json,subprocess,sys
A='/home/user/aosp/src/bionic/libc'; res=subprocess.run(['clang','-print-resource-dir'],capture_output=True,text=True).stdout.strip()
H='arpa/inet dirent errno fcntl netdb poll pthread sched signal spawn stdio stdlib string strings sys/mman sys/random sys/resource sys/socket sys/stat sys/utsname sys/wait time unistd unwind sys/auxv sys/epoll sys/eventfd sys/vfs sys/system_properties android/api-level dlfcn sys/syscall ifaddrs termios sys/ioctl locale math'.split()
src='#define _GNU_SOURCE 1\n'+''.join(f'#include <{h}.h>\n' for h in H)
I=['-nostdinc','-isystem',res+'/include','-isystem',A+'/include','-isystem',A+'/kernel/uapi/asm-arm64','-isystem',A+'/kernel/uapi','-isystem',A+'/kernel/android/uapi']
o=subprocess.run(['clang','--target=aarch64-linux-android29',*I,'-x','c','-','-fsyntax-only','-Xclang','-ast-dump=json','-w'],input=src,capture_output=True,text=True)
if o.returncode: print(o.stderr[:800])
ast=json.loads(o.stdout); fn={}
for n in ast['inner']:
    if n['kind']=='FunctionDecl' and n['name'] not in fn:
        t=n['type']; ret=t.get('desugaredQualType',t['qualType']); ps=[p['type'].get('desugaredQualType',p['type']['qualType']) for p in n.get('inner',[]) if p['kind']=='ParmVarDecl']
        fn[n['name']]=(ret.split('(')[0].strip(),ps,n.get('variadic',False))
W={'int':'i32','unsigned int':'u32','long':'i64','unsigned long':'u64','short':'i16','unsigned short':'u16','char':'i8','unsigned char':'u8','void':'void','long long':'i64','unsigned long long':'u64','double':'f64','float':'f32','_Bool':'bool'}
def c(t):
    t=re.sub(r'\b(const|volatile|restrict|_Nonnull|_Nullable|__restrict|__unused)\b','',t); t=re.sub(r'__attribute__\(\(.*?\)\)|_Null\w+','',t).strip()
    if '*' in t or '[' in t or '(' in t: return 'ptr'
    return W.get(re.sub(r'\s+',' ',t).strip(),t.strip())
def v(t):
    t=t.strip()
    if t in('usize','isize'): return 'u64' if t=='usize' else 'i64'
    if t.startswith('Ptr<') or '[]' in t or 'null' in t or t in('StrBytes',) or t.startswith('CFunction'): return 'ptr'
    return t
T=sys.argv[1]; bad=0; seen=set()
for p in glob.glob('std/**/*.velt',recursive=True):
    if '.test.' in p or re.search(r'darwin|win32|windows|wasi|wasm|kqueue|afd|win_|unwind_seh|c_library/linux|threads\.velt$',p): continue
    for m in re.finditer(r'declare c\("c"[^)]*\)\s+function\s+(\w+)(\$\w+)?\(([^)]*(?:\([^)]*\)[^)]*)*)\)\s*:\s*([^;]+);',open(p).read()):
        n=m.group(1); ps=[x for x in re.split(r',\s*(?![^<]*>)',re.sub(r'\s+',' ',m.group(3)).strip().rstrip(',')) if x]
        va=any(x.startswith('...') for x in ps); mine=[v(x.split(':',1)[1]) for x in ps if not x.startswith('...')]; ret=v(m.group(4))
        if n.startswith('mi_'): continue
        if n not in fn: print('no header:',n,p); continue
        cr,cp,cv=fn[n]; theirs=[c(x) for x in cp]; r=c(cr)
        if mine!=theirs or (ret!=r) or va!=cv:
            k=(n,tuple(mine),ret)
            if k not in seen: seen.add(k); print(f'{n}: std {mine} -> {ret}{" ..." if va else ""} | bionic {theirs} -> {r}{" ..." if cv else ""}  {p}')
