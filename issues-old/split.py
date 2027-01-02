import re,os
W='/home/user/w/'
def rd(p): return open(p).read()
def wr(p,s):
  os.makedirs(os.path.dirname(p),exist_ok=True); open(p,'w').write(s)
def cut(s,start,end=None):
  i=s.index(start); j=len(s) if end is None else s.index(end,i); return s[:i]+s[j:], s[i:j]
# gjson: how types grow
p=W+'gjson/crates/velt_sema/src/generated/demand.rs'; s=rd(p)
m=re.search(r'(?:^///[^\n]*\n)+(?:#\[[^\n]*\n)*fn grows\(',s,re.M); i=m.start(); body=s[i:]; s=s[:i]
# a trailing tests module stays
t=''
k=re.search(r'^#\[cfg\(test\)\]',body,re.M)
if k: t=body[k.start():]; body=body[:k.start()]
body=body.replace('\nfn grows(','\npub(super) fn grows(').replace('pub(crate) fn depth(','pub(crate) fn depth(')
s=s.rstrip()+'\n'+('\n'+t if t else '')
s=s.replace('#[path = "demand_kept.rs"]','#[path = "demand_growth.rs"]\nmod growth;\n#[path = "demand_kept.rs"]',1)
wr(p,s); wr(W+'gjson/crates/velt_sema/src/generated/demand_growth.rs','//! Whether the types a demand carries end: how deep one nests, and a type whose fields never do.\n\n'+body)
# idx
p=W+'idx/crates/velt_sema/src/body/expr/ops.rs'; s=rd(p)
s,f=cut(s,'    /// Is one of `l` and `r` a union and the other','    /// The rest of [`binary`]'); wr(p,s)
q=W+'idx/crates/velt_sema/src/body/expr/identity_eq.rs'; t=rd(q); n=len(t.split('\n')); print('identity_eq',n)
i=t.index('impl FnCx<'); i=t.index('\n',i)+1
t=t[:i]+f.replace('    fn union_beside','    pub(super) fn union_beside')+t[i:]; wr(q,t)
# pop
p=W+'pop/crates/velt_sema/src/collect/sigs.rs'; s=rd(p)
s,f=cut(s,"/// An async function's declared return type",'/// Params of async functions'); 
wr(W+'pop/crates/velt_sema/src/collect/async_ret.rs','//! The result type an async function declares.\n\nuse velt_common::Diagnostic;\nuse velt_syntax::ast;\n\nuse crate::ctx::Ctx;\nuse crate::hir::{TyId, TyKind};\n\n'+f.replace('\nfn async_ret(','\npub(super) fn async_ret(').rstrip()+'\n')
s=re.sub(r'\basync_ret\(cx','super::async_ret::async_ret(cx',s); wr(p,s)
p=W+'pop/crates/velt_sema/src/collect/mod.rs'; s=rd(p)
m=re.search(r'^(pub\(crate\) |pub\(super\) )?mod ',s,re.M); s=s[:m.start()]+'mod async_ret;\n'+s[m.start():]; wr(p,s)
# mval: the report of fn_hiding, the arrow of a method value
p=W+'mval/crates/velt_sema/src/fn_hiding.rs'; s=rd(p)
m=re.search(r'(?:^///[^\n]*\n)+fn param_names\(',s,re.M); i=m.start(); j=s.index('/// A function hidden into a type in the program is refused',i)
f=s[i:j]; m2=re.search(r'(?:^///[^\n]*\n)+fn shown\(',s,re.M); f0=s[m2.start():i]; s=s[:m2.start()]+s[j:]
s=s.replace('mod instances;\n','mod instances;\nmod report;\n',1).replace('use follow::{','use report::report;\nuse follow::{',1)
wr(p,s); wr(W+'mval/crates/velt_sema/src/fn_hiding/report.rs','//! What the pass reports of a widening.\n\nuse velt_common::{Diagnostic, Span};\n\nuse crate::ctx::Ctx;\nuse crate::hir::{DefId, TyId, TyKind};\n\n'+f0+f.replace('\nfn report(','\npub(super) fn report(').rstrip()+'\n')
p=W+'mval/crates/velt_sema/src/body/expr/method_value.rs'; s=rd(p)
s,f=cut(s,'/// Per parameter, its default when that is a literal;'); k=re.search(r'^#\[cfg\(test\)\]',f,re.M); print('tail of method_value',len(f.split('\n')), [x for x in re.findall(r'^(?:pub\(\w+\) )?fn (\w+)',f,re.M)], bool(k))
open('/tmp/mv_tail','w').write(f)
