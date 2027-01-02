import re
W='/home/user/w/mval/crates/velt_sema/src/body/expr/'
s=open(W+'method_value.rs').read(); f=open('/tmp/mv_tail').read()
s=s[:s.index('/// Per parameter, its default when that is a literal;')].rstrip()+'\n'
vis=dict((m[2],m[1] or '') for m in re.finditer(r'^(pub\([\w :]+\) )?fn (\w+)',f,re.M))
g=re.sub(r'^(pub\(([\w :]+)\) )?fn (\w+)',lambda m:('pub(in crate::body::expr) ' if not m[1] or m[2]=='super' else m[1])+'fn '+m[3],f,flags=re.M)
priv=[n for n,v in vis.items() if not v]; pub={}
for n,v in vis.items():
  if v: pub.setdefault(v.strip(),[]).append(n)
used=[n for n in priv if re.search(r'\b'+n+r'\(',s)]
lines='mod syntax;\n'+''.join(f'{v} use syntax::{{{", ".join(ns)}}};\n' for v,ns in pub.items())+(f'use syntax::{{{", ".join(used)}}};\n' if used else '')
i=s.index('use velt_common::{Diagnostic, Span};')
s=s[:i]+'#[path = "method_value_syntax.rs"]\n'+lines+'\n'+s[i:]
open(W+'method_value.rs','w').write(s)
open(W+'method_value_syntax.rs','w').write('//! What a method read as a value is in the source: the paths it is read from, and the arrow it\n//! stands for.\n\nuse velt_common::Span;\nuse velt_syntax::ast;\n\nuse super::synth;\n\n'+g)
print(vis)
