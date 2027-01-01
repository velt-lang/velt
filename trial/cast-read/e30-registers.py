"""Linux x86_64, only the captured IR of the four Row.size benchmarks.
Use a nullable Error pointer as the second word. Keep the original cold exits.
Adjust definitions and both calls in velt_main. No other function changes ABI.
"""
import re,sys
from pathlib import Path
src,dst=map(Path,sys.argv[1:])
ir=src.read_text()
pair='{ i64, ptr }'
methods=[]
sites=[]
def callee(m):
    name=m[1]
    methods.append(name)
    h,body=m[0].split('entry:\n',1)
    assert 'dereferenceable(16) %p1)' in h and '%p2' not in h,h
    h=h.replace('void @',pair+' @').split(' %p0, ptr')[0]+' %p0)'+h.split('%p1)')[1]
    k=0
    def ret(_):
        nonlocal k
        k+=1
        x='%ret.'+str(k)+'.'
        return f"""  {x}tag = load i8, ptr %p1, align 8
  {x}ok = icmp eq i8 {x}tag, 0
  {x}payload = getelementptr inbounds i8, ptr %p1, i64 8
  {x}word = load i64, ptr {x}payload, align 8
  {x}maybe = inttoptr i64 {x}word to ptr
  {x}err = select i1 {x}ok, ptr null, ptr {x}maybe
  {x}val = select i1 {x}ok, i64 {x}word, i64 0
  {x}a = insertvalue {pair} poison, i64 {x}val, 0
  {x}r = insertvalue {pair} {x}a, ptr {x}err, 1
  ret {pair} {x}r"""
    body=re.sub('  ret void',ret,body)
    assert k>0
    return h+'entry:\n  %p1 = alloca [16 x i8], align 8\n'+body
def caller(m):
    def call(c):
        fn,arg,out=c.groups()
        sites.append(fn)
        x='%pair.'+str(len(sites))+'.'
        return f"""  {x}r = call {pair} {fn}(ptr {arg})
  {x}val = extractvalue {pair} {x}r, 0
  {x}err = extractvalue {pair} {x}r, 1
  {x}fail = icmp ne ptr {x}err, null
  {x}tag = zext i1 {x}fail to i8
  {x}word = ptrtoint ptr {x}err to i64
  {x}payload = select i1 {x}fail, i64 {x}word, i64 {x}val
  store i8 {x}tag, ptr {out}, align 8
  {x}dst = getelementptr inbounds i8, ptr {out}, i64 8
  store i64 {x}payload, ptr {x}dst, align 8"""
    return re.sub(r'^  call void (%t\d+)\(ptr (%t\d+), ptr (%t\d+)\)$',call,m[0],flags=re.M)
if 'any_subclass_calls' not in str(src):
    assert not re.search(r'call .*@"_V1[ABC]M4size"',ir)
    ir=re.sub(r'^define internal void @"(_V1[ABC]M4size)"\(.*?^}',callee,ir,flags=re.S|re.M)
    ir=re.sub(r'^define dso_local i32 @"velt_main"\(.*?^}',caller,ir,flags=re.S|re.M)
    assert len(methods)==(2 if 'casthot' in str(src) else 3),methods
    assert len(sites)==(1 if 'casthot' in str(src) else 2),sites
print(src,methods,sites)
dst.write_text(ir)
