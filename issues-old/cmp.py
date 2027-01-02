import re,sys
for p in open(sys.argv[1]).read().split():
  r={}
  for k in('main','v060','node'):
    try:r[k]=re.sub(r'\x1b\[[0-9;]*m','',open(p+'.out/'+k).read())
    except:pass
  print('##',p[6:], 'SAME' if r['main']==r.get('node') else '')
  if r['main']!=r.get('node'):
    for k in r:
      if k=='v060' and r[k]==r['main']: print(' v060=main');continue
      print(f' [{k}]',' / '.join(l[:140] for l in r[k].split('\n') if l.strip() and not re.match(r'^\s*(at |\^|node:|trigger|Node.js)',l))[:340])
