import re,collections
D='/home/user/b9/tmp/'
def load(f):
    C=collections.Counter(); Ir=collections.Counter(); inc=collections.Counter(); E=collections.Counter(); fn=c=None; nx=False
    cl=lambda s:re.sub(r"'\d+$",'',re.sub(r'::h[0-9a-f]{16}','',s.strip()))
    for l in open(f,errors='replace'):
        if l.startswith('fn='): fn=cl(l[3:])
        elif l.startswith('cfn='): c=cl(l[4:])
        elif l.startswith('calls='): C[c]+=int(l[6:].split()[0]); E[(fn,c)]+=int(l[6:].split()[0]); nx=True
        elif l[0] in '0123456789+-*' and fn:
            v=int(l.split()[1]) if len(l.split())>1 else 0
            if nx: inc[c]+=v if c!=fn else 0; nx=False
            else: Ir[fn]+=v
    return C,Ir,inc,E
a=load(D+'cl.0.6.0b.20675.out'); b=load(D+''+__import__('sys').argv[1]+'')
W=['FnCx>::expr','FnCx>::args_in_rounds','FnCx>::check_call','FnCx>::local_expr','FnCx>::try_coerce_value','FnCx>::try_coerce_as_is','FnCx>::binary','FnCx>::ident_expr','driver::check_body','driver::check_fn','FnCx>::simple_decl','FnCx>::stmt','Frame>::new','Frame as core::clone::Clone>::clone','FnLower>::call_def','FnLower>::lower_fn','Ctx>::is_copy_depth','Ctx>::mentions_err_var','fresh_depth','Ctx>::own_clone','FnCx>::member_value','FnLower>::expr']
for w in W:
    g=lambda x,i: sum(v for k,v in x[i].items() if k.endswith(w)); print(f'{w:42} calls {g(a,0):8} {g(b,0):8}   own Ir M {g(a,1)/1e6:7.1f} {g(b,1)/1e6:7.1f}  incl {g(a,2)/1e6:7.0f} {g(b,2)/1e6:7.0f}')
for w in ('driver::check_body','driver::check_fn','Frame as core::clone::Clone>::clone','Frame>::new'):
    for n,x in (('060',a),('b15',b)): print(n,w,[(p[-80:],v) for (p,c),v in x[3].most_common() if c.endswith(w)][:5])
print('velt_sema by inclusive, b15 minus 060')
for k,v in sorted(((k,b[2][k]-a[2][k]) for k in b[2] if 'velt_sema' in k),key=lambda t:-t[1])[:45]: print(f'{v/1e6:7.0f}M incl {a[2][k]/1e6:6.0f} -> {b[2][k]/1e6:6.0f} calls {a[0][k]} -> {b[0][k]} {k[-90:]}')
