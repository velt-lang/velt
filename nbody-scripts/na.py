import re,sys
f,o,attr=sys.argv[1:4]
s=open(f).read()
m=re.search(r'  (%t\d+) = call i64 (@"_V3stdP4langP5hooksP4heapN9heapAlloc")\(i64 280, i64 8\)\n  store i64 \1, ptr (%l\d+), align 8\n',s)
t,fn,l=m.groups()
s=s.replace(m[0],f'  {t} = call ptr @wrapalloc(i64 280, i64 8)\n  store ptr {t}, ptr {l}, align 8\n')
# the reader: load i64 l; inttoptr
r=re.search(r'  (%t\d+) = load i64, ptr '+re.escape(l)+r', align 8\n  (%t\d+) = inttoptr i64 \1 to ptr\n',s)
s=s.replace(r[0],f'  {r[2]} = load ptr, ptr {l}, align 8\n')
s=re.sub(re.escape(l)+r" = alloca i64",l+" = alloca ptr",s,count=0) if False else s
s+=f'\ndefine internal {attr} ptr @wrapalloc(i64 %a, i64 %b) noinline {{\n  %r = call i64 {fn}(i64 %a, i64 %b)\n  %p = inttoptr i64 %r to ptr\n  ret ptr %p\n}}\n'
open(o,"w").write(s)
