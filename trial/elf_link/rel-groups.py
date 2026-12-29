"""Attribute Linux x64 RELATIVE relocations of the unstripped guided compiler.
Use rel_probe alongside this script with pie, pie.rels and pie.nm as its inputs.
"""
from rel_probe import *
from collections import deque
bs=sorted(a-16 for a,x in rels.items() if where(x)[2]=='.rodata' and raw(a)==b'array_filled')
size=974*192
# For matching rows, all name fields, stored data, and pointer offsets must agree.
def rows(b):
    return [raw(b+192*i+j) for i in range(size//192) for j in (16,32,48)]
def offsets(lo,hi):
    return [a-lo for a in positions[bisect_right(positions,lo-1):bisect_right(positions,hi-1)]]
positions=sorted(rels)
def group_at(bases,n):
    b=bases[0]
    off=offsets(b,b+n)
    assert all(offsets(c,c+n)==off and data(c,n)==data(b,n) for c in bases)
    return off
assert len(bs)==6 and all(rows(b)==rows(bs[0]) for b in bs)
def inner(a):
    return where(rels[a])[2]=='.data.rel.ro'
hooks={b+a for a in group_at(bs,size) for b in bs}
print('tables',*[hex(b) for b in bs])
# The named copy tells the size of each signature subarray. Follow each such
# pointer in all copies, relying only on identical bytes and pointer offsets.
pending=deque([tuple(bs)])
seen=set()
nested=set()
unresolved=set()
while pending:
    bases=pending.popleft()
    if bases in seen:continue
    seen.add(bases)
    if bases==tuple(bs): n=size
    else:
        sizes={sym(x)[1]-x for x in bases if sym(x)[0]==x}
        if len(sizes)!=1:
            unresolved.add(bases)
            continue
        n=sizes.pop()
    for off in group_at(bases,n):
        if bases!=tuple(bs): nested.update(b+off for b in bases)
        if inner(bases[0]+off):
            pending.append(tuple(rels[b+off] for b in bases))
print('signature subarrays',len(seen)-1,'unknown size',len(unresolved))
assert not hooks & nested
def classify(a):
    if a in hooks:return 'HOOKS'
    if a in nested:return 'HOOKS signature data'
    s=where(a)[2]
    if s!='.data.rel.ro': return s
    p=path(a)
    if p:
        if p.startswith('crates/'):return '.rs '+p.split('/')[1]
        if 'cranelift-' in p:return '.rs Cranelift'
        if '/rustc/' in p:return '.rs Rust'
        return '.rs dependencies and generated'
    x=rels[a]
    if where(x)[2]=='.text': return 'function pointers (includes vtables)'
    for start,length,name in [(0x405d908,0x2860,'std module names'),(0x4150698,0x2580,'x86 intrinsics'),(0x4060ea0,0x17d8,'std keys'),(0x3fd8210,0xd20,'Cranelift x86 settings'),(0x40635f8,171*16,'ENTRY_MODULES'),(0x418f4f0,171*16,'ENTRY_MODULES')]:
        if start<=a<start+length:return name
    return 'other references to '+where(x)[2]
show({a:classify(a) for a in rels},38)
all_hooks=hooks|nested
print('at least one hook pointer',len({a//4096 for a in all_hooks}))
print('exclusively hook',len({a//4096 for a in all_hooks}-{a//4096 for a in rels if a not in all_hooks}))
# Look for duplicate tables of literal strings by their run of identical
# address/length pairs (allowing structs with other fields in between).
hits=defaultdict(list)
for a,x in rels.items():
    if where(a)[2]=='.data.rel.ro' and where(x)[2]=='.rodata' and a not in all_hooks:
        b=raw(a)
        if b.isascii() and len(b)>1 and not path(a):hits[b].append(a)
for b in (b'__holdLease',b'prelude_array',b'nodejs.util.inspect.custom',b'llvm.x86.sse42.crc32.32.8',b'has_sse3'):
    print(b,len(hits[b]))
pairs=defaultdict(list)
for b,addrs in hits.items():
    if len(addrs)>128:continue
    for i,a in enumerate(addrs):
        for c in addrs[i+1:]:pairs[c-a].append((a,b))
for d,ls in sorted(pairs.items(),key=lambda z:-len(z[1]))[:5]:
    print('same displacement',d,len(ls),[t[:38] for a,t in ls[:4]])
