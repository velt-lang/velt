import glob,os,re,json,collections
T={i['number']:i['title'] for i in json.load(open('all.json'))}
def rd(p):
  try:s=open(p,errors='replace').read()
  except: return None
  return re.sub(r'\x1b\[[0-9;]*m','',s)
rows=[]
for d in glob.glob('progs/*/*.out'):
  n=int(d.split('/')[1]);m,v,k=[rd(d+'/'+x) for x in('main','v060','node')]
  st=lambda s:None if s is None else s.strip().split('\n')[-1]
  def kind(s):
    if s is None:return '-'
    if re.search('internal compiler error|panicked at',s):return 'ICE'
    if 'debug-alloc:' in s:return 'ALLOC'
    e=st(s)
    if e=='exit 0':return 'ok'
    if e in('exit 124','exit 137'):return 'hang'
    if e in('exit 139','exit 134'):return 'SIG'
    if re.search(r'^error',s,re.M):return 'refused'
    return 'stop'
  km,kv,kn=kind(m),kind(v),kind(k)
  rows.append((n,os.path.basename(d)[:-4],km,kv,kn,'same' if m==k else 'diff'))
rows.sort(reverse=True);json.dump(rows,open('rows.json','w'))
print(collections.Counter((r[2],r[4],r[5]) for r in rows))
print('v060 ok&=node, main not:',[(r[0],r[1],r[2]) for r in rows if r[5]!='same' and rd(f'progs/{r[0]}/{r[1]}.out/v060')==rd(f'progs/{r[0]}/{r[1]}.out/node') and r[4]!='refused'])
print('special',[(r[:3]) for r in rows if r[2] in('ICE','ALLOC','SIG','hang')])
