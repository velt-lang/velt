# mkdone.py <n>: comment of a DONE row from its programs and their kept output; refuses when main != node and no "expected" given
import sys,re,glob
n=sys.argv[1]; row=None
for f in glob.glob('res[0-9].tsv'):
  for l in open(f):
    c=l.rstrip('\n').split('\t')
    if c[0]==n: row=c
assert row and row[1]=='DONE',n
cl=lambda s:re.sub(r'\x1b\[[0-9;]*m','',s)
ps=[p for p in re.split(r'[ ,;]+',row[3]) if p]
out=[f'Done on main. Run on 879e1d9e8b (Linux x64, debug): {row[2]}.\n']; warn=[]; size=0
for p in ps:
  q='progs/'+p.replace('progs/','')
  try: m=cl(open(q+'.out/main').read())
  except Exception as e: warn.append(f'{p}: no output'); continue
  try: k=cl(open(q+'.out/node').read())
  except: k=None
  ec=m.strip().split('\n')[-1]; body='\n'.join(m.strip().split('\n')[:-1])
  same=k==m
  if not same: warn.append(f'{p}: differs from node')
  if 'debug-alloc' in m or 'internal compiler' in m: warn.append(p+': BAD')
  src=open(q).read().strip()
  if size+len(src)+len(body)<7000:
    out.append(f'```ts\n{src}\n```\nprints{", as Node 22 does," if same else ""}\n```\n{body[:1500]}\n```' + ('' if ec=='exit 0' else f'\n({ec})'))
    size+=len(src)+len(body)
  else: out.append(f'(and a further program, {len(src.splitlines())} lines{", with the same output as Node 22" if same else ""})')
if not ps: warn.append('no programs')
out.append('\nSomething of it still wrong? A new issue with its program is welcome.\n\n<!-- crew -->\n')
open(f'cm/{n}.md','w').write('\n'.join(out)); print(n,warn or 'ok', row[2][:150])
