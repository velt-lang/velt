"""cut.py <std in> <std out> <list of modules|all> [keep file]: a copy of std in which the body of every function and
method of the listed modules that is neither generic nor in a generic class nor compiled into the compiler's own use is
one call of the C library's abort. Signatures stay. keep file: 'file.velt:line' or 'file.velt:*' lines not to cut.
Prints how many were cut, left, and why."""
import sys,os,re,shutil,collections
src,dst,mods=sys.argv[1:4]; keep=set(open(sys.argv[4]).read().split()) if len(sys.argv)>4 and os.path.exists(sys.argv[4]) else set()
mods=None if mods=='all' else [m.strip() for m in open(mods) if m.strip() and m[0]!='#']
KW={'if','for','while','switch','return','catch','function','new','typeof','await','super','do','else','throw','match','unsafe'}
DECL='\n// Measuring only: the end of a function whose body is cut out.\ndeclare c("c") function abort$abort(): void;\n'
TOK=re.compile(r'''\s+|//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|[A-Za-z_$#][\w$]*|\d[\w.]*|=>|\?\.|\?\?|[-+*/%&|^!=<>]=|&&|\|\||.''',re.S)
def toks(s):
    out=[]; i=0; n=len(s); prev=None
    while i<n:
        if s[i]=='`': i2=tmpl(s,i); out.append(('t',i,i2)); prev='t'; i=i2; continue
        if s[i]=='/' and s[i+1:i+2] not in ('/','*') and (prev is None or prev in '(,=:[!&|?{};+' or prev in ('return','=>','&&','||','case')):
            j=i+1; cls=False
            while s[j]!='\n':
                if s[j]=='\\': j+=2; continue
                if s[j]=='[': cls=True
                elif s[j]==']': cls=False
                elif s[j]=='/' and not cls: break
                j+=1
            if s[j]=='/':
                j+=1
                while s[j].isalpha(): j+=1
                out.append(('t',i,j)); prev='t'; i=j; continue
        m=TOK.match(s,i); t=m[0]
        if not (t[0].isspace() or t.startswith('//') or t.startswith('/*')): out.append((t,i,m.end())); prev=t if t[0] not in '"\'' else 't'
        i=m.end()
    return out
def tmpl(s,i):
    i+=1
    while s[i]!='`':
        if s[i]=='\\': i+=2; continue
        if s[i:i+2]=='${':
            i+=2; d=1
            while d:
                if s[i]=='`': i=tmpl(s,i); continue
                if s[i] in '"\'':
                    q=s[i]; i+=1
                    while s[i]!=q: i+=2 if s[i]=='\\' else 1
                elif s[i]=='{': d+=1
                elif s[i]=='}': d-=1
                i+=1
            continue
        i+=1
    return i+1
O={'(':')','[':']','{':'}'}
def match(T,k):
    d=0
    while True:
        t=T[k][0]
        if t in O: d+=1
        elif t in (')',']','}'):
            d-=1
            if d==0: return k
        k+=1
def angle(T,k):
    d=0
    while True:
        t=T[k][0]
        if t=='<': d+=1
        elif t=='>':
            d-=1
            if d==0: return k
        elif t in O: k=match(T,k)
        k+=1
def body(T,k):
    "k: the token after ')'; the index of the body's '{', or None"
    if T[k][0]=='{': return k
    if T[k][0]!=':': return None
    k+=1; op=True
    while k<len(T):
        t=T[k][0]
        if t=='{':
            if op: k=match(T,k)+1; op=False; continue
            return k
        if t in ('(','['): k=match(T,k)+1; op=False; continue
        if t=='<': k=angle(T,k)+1; op=False; continue
        if t in (';','}'): return None
        op=t in ('|','&','=>','readonly','keyof','typeof','is','extends','?',':','asserts'); k+=1
    return None
SRC=''.join(open(f'/home/user/b9/tip/crates/velt_common/src/std_hooks/{f}').read() for f in os.listdir('/home/user/b9/tip/crates/velt_common/src/std_hooks') if f.endswith('.rs') and 'test' not in f)+open('/home/user/b9/tip/crates/velt_common/src/std_hooks.rs').read()
HOOK={(m[1],m[2]):m[3] for m in re.finditer(r'=>\s*(\w+),\s*"(\w+)",\s*sig\(((?:[^()]|\((?:[^()]|\([^()]*\))*\))*)\)',SRC)}
def touch(rel,name,ps,sig):
    "what a stub does with its parameters so that their modes stay: ps the parameters' text split at the top level"
    out=''; h=HOOK.get((rel[:-5].replace('/','_'),name)); modes=[]
    if h:
        a=h[h.index('(')+1:h.rindex('->')].rstrip().rstrip(')'); d=0; cur=''
        for ch in a+',':
            if ch==',' and d==0: modes.append(cur.strip()); cur=''; continue
            d+=(ch in '([')-(ch in ')]'); cur+=ch
    for i,p in enumerate(ps):
        n=re.match(r'\w+',p.strip()); m=modes[i] if i<len(modes) else ''
        if n and ('Mut<string>' in p or m=='&mut string'): out+=f' unsafe {{ cutStore({n[0]}, 0, 0, 0); }}'
        elif n and m.startswith('move '): out+=f' const cut{i} = {n[0]};'
        elif m.startswith('&mut'): return None
    return out
why=collections.Counter(); done=[]
def one(path,rel):
    s=open(path).read(); T=toks(s); cuts=[]; line=lambda p:s.count('\n',0,p)+1
    def fn(k,name,scope,flags):
        "k at '(' or '<'"
        if T[k][0]=='<': why['generic']+=1; g=True; k=angle(T,k)+1
        else: g=False
        if T[k][0]!='(': return k
        e=match(T,k); b=body(T,e+1)
        if b is None: return e+1
        c=match(T,b); l=line(T[k][1])
        if g: pass
        elif scope: why[scope]+=1
        elif f'{rel}:{name}' in keep or f'{rel}:{l}' in keep or f'{rel}:*' in keep: why['kept']+=1
        elif flags&{'comptime','const','extend','intrinsic'} : why['/'.join(sorted(flags))]+=1
        elif '*' in flags: why['generator']+=1
        elif name=='constructor': why['constructor']+=1
        elif c==b+1: why['empty']+=1
        else:
            ps=[]; d=0; st=T[k][2]
            for q in range(k+1,e):
                t=T[q][0]; d+=(t in O or t=='<')-(t in (')',']','}','>'))
                if t==',' and d==0: ps.append(s[st:T[q][1]]); st=T[q][2]
            ps.append(s[st:T[e][1]]); w=touch(rel,name,ps,None)
            if w is None: why['&mut hook']+=1
            else: cuts.append((T[b][1],T[c][2],name,l,w))
        return c+1
    def level(k,end,cls,scope):
        flags=set()
        while k<end:
            t=T[k][0]
            if t=='@':
                k+=2
                while T[k][0]=='.': k+=2
                if T[k][0]=='(': k=match(T,k)+1
                continue
            if not cls and t=='function' :
                k+=1
                if T[k][0]=='*': flags.add('*'); k+=1
                if 'declare' in flags:
                    while T[k][0]!=';' : k=match(T,k)+1 if T[k][0] in O else k+1
                    flags=set(); continue
                n=T[k][0]; k=fn(k+1,n,scope,flags); flags=set(); continue
            if not cls and t in ('class','struct','extend','interface','enum','namespace'):
                g=scope
                j=k+1
                if t=='interface' or t=='enum':
                    while T[j][0]!='{': j=angle(T,j)+1 if T[j][0]=='<' else j+1
                    k=match(T,j)+1; flags=set(); continue
                if t=='extend' and T[j][0] in ('<',): g='generic class'
                if t!='extend' and T[j+1][0]=='<': g='generic class'
                while T[j][0]!='{':
                    if T[j][0]=='<' : j=angle(T,j)
                    elif T[j][0] in ('(','['): j=match(T,j)
                    elif T[j][0]==';' : break
                    j+=1
                if T[j][0]!='{': k=j+1; continue
                e=match(T,j); level(j+1,e,True,g); k=e+1; flags=set(); continue
            if not cls and t in ('const','let','type','import','export') :
                if t=='export' and T[k+1][0] not in ('{','*'): k+=1; continue
                if t=='const' and T[k+1][0]=='function': flags.add('const'); k+=1; continue
                while T[k][0]!=';':
                    k=match(T,k)+1 if T[k][0] in O else k+1
                    if k>=end: break
                k+=1; flags=set(); continue
            if cls:
                if t in ('static','async','private','public','protected','readonly','override','get','set','abstract','mut') and T[k+1][0] not in ('(','<',':','=',';','?'): flags.add(t); k+=1; continue
                if t=='*': flags.add('*'); k+=1; continue
                n=t; k=match(T,k)+1 if t=='[' else k+1
                if T[k][0]=='?': k+=1
                if T[k][0] in ('(','<'): k=fn(k,n,scope,flags); flags=set(); continue
                while k<end and T[k][0]!=';':
                    k=match(T,k)+1 if T[k][0] in O else k+1
                k+=1; flags=set(); continue
            if t in (';','}'): flags=set()
            else: flags.add(t)
            k=match(T,k)+1 if t in O else k+1
    level(0,len(T),False,None)
    if not cuts: return
    o=s
    for a,b,n,l,w in sorted(cuts,reverse=True):
        # same number of lines, so that later positions stay
        nl=o.count('\n',a,b); o=o[:a]+'{'+w+' unsafe { abort$abort(); } while (true) {}'+'\n'*nl+'}'+o[b:]; done.append(f'{rel}:{l} {n}')
    open(path,'w').write(o.rstrip('\n')+'\n'+DECL+('import { strStoreWords as cutStore } from "velt/lang/intrinsics";\n' if 'cutStore(' in o else ''))
shutil.rmtree(dst,ignore_errors=True); shutil.copytree(src,dst,ignore=shutil.ignore_patterns('*.test.velt'))
for r,_,fs in os.walk(dst):
    for f in sorted(fs):
        if not f.endswith('.velt') or f=='package.velt': continue
        rel=os.path.relpath(r+'/'+f,dst)
        if '/generate' in '/'+rel or rel.startswith(('generate/','package/','reflect/')): continue
        if mods is not None and not any(rel==m or rel.startswith(m.rstrip('*')) and m.endswith('*') for m in mods): continue
        try: one(r+'/'+f,rel)
        except IndexError: why['file not read']+=1; print('not read',rel)
open(dst+'.cut','w').write('\n'.join(sorted(done))+'\n'); print('cut',len(done),dict(why))
