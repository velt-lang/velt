import re,collections
CR=r'(velt_[a-z_0-9]+|vpm|veltc|cranelift_[a-z_]+|regalloc2|rustls\w*|ring|gimli|object|hashbrown|serde\w*|clap\w*|blake3|sha2|ureq|indexmap|regex\w*|core|alloc|std|mimalloc)'
def load(f):
    C=collections.Counter(); K=collections.Counter(); S=collections.Counter(); n=collections.Counter(); M=collections.Counter()
    for l in open(f,errors='replace'):
        m=re.match(r'^([0-9a-f]+)\s+([0-9a-f]+)\s+(\w)\s+(.*)$',l.rstrip('\n'))
        if not m: continue
        sz=int(m[2],16); t=m[3].lower(); name=m[4]; K[t]+=sz
        if t not in 'tw': continue
        base=re.sub(r'^<+(?:impl )?&?(?:mut )?','',name); c=re.match(CR+r'(?=::|_|\b)',base); inner=re.search(r'(velt_[a-z_0-9]+|veltc|vpm|cranelift_[a-z]+)::',name)
        k=c[1] if c else 'other/C'
        if 'drop_in_place' in name: k='drop glue of '+(inner[1] if inner else 'others')
        elif k in ('core','alloc','std','hashbrown','indexmap') and inner: k=inner[1]+' (generics of core, std, hashbrown)'
        C[k]+=sz; n[k]+=1; S[re.sub(r'::<.*','',name)]+=sz
        x=re.match(r'^<*(velt_sema(?:::[a-z_0-9]+)+)',base)
        if x: M['::'.join(x[1].split('::')[:3])]+=sz
        elif base.startswith('velt_sema::body::FnCx'): M['velt_sema::body::FnCx (methods)']+=sz
    return C,K,S,n,M
a,ka,sa,na,ma=load('tmp/nm.velt'); b,kb,sb,nb,mb=load('tmp/nm.veltc')
print('by symbol kind, MB: 0.6.0',{k:round(v/1e6,1) for k,v in ka.most_common(5)},' b15',{k:round(v/1e6,1) for k,v in kb.most_common(5)})
print(f"{'code by crate, MB':58}{'0.6.0':>7}{'b15':>7}{'diff':>7}   functions")
for k in sorted(set(a)|set(b),key=lambda k:-(b[k]-a[k]))[:20]: print(f'{k:58}{a[k]/1e6:7.2f}{b[k]/1e6:7.2f}{(b[k]-a[k])/1e6:+7.2f}   {na[k]} -> {nb[k]}')
print('velt_sema by module:'); 
for k in sorted(set(ma)|set(mb),key=lambda k:-(mb[k]-ma[k]))[:14]: print(f'  {k:56}{ma[k]/1e6:7.2f}{mb[k]/1e6:7.2f}{(mb[k]-ma[k])/1e6:+7.2f}')
print('largest functions, KB:'); 
for k,v in sb.most_common(16): print(f'  {v/1e3:8.0f} (0.6.0 {sa[k]/1e3:6.0f})  {k[:110]}')
for nme,x in (('0.6.0',a),('b15',b)): print(nme,'total code',round(sum(x.values())/1e6,1))
import statistics
