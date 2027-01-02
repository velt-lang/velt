import json,subprocess,glob,time
want={}
for f in glob.glob('res[0-9L].tsv'):
  for l in open(f):
    c=l.split('\t')
    if c[0].isdigit():
      if int(c[0]) in want and want[int(c[0])]!=c[1]: print('twice',c[0],want[int(c[0])],c[1])
      want[int(c[0])]=c[1]
live={}
for p in range(1,20):
  a=json.loads(subprocess.run(['gh','api',f'repos/velt-lang/velt/issues?state=open&per_page=100&page={p}'],capture_output=True,text=True).stdout)
  if not a: break
  for i in a:
    if 'pull_request' not in i and i['number']<7000: live[i['number']]=(i['milestone'] or {}).get('number')
M={'MUST':10,'LATER':11}; n=0
print('open',len(live),'without class',[x for x in live if x not in want],'DONE but open',[x for x in live if want.get(x)=='DONE'])
fix=[(x,M.get(want.get(x))) for x,m in live.items() if x in want and m!=M.get(want[x])]
print('to set',len(fix))
json.dump(fix,open('fix.json','w'))
