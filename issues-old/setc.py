import sys,glob
# setc.py < lines "n<TAB>class<TAB>text<TAB>progs": replaces rows
new={l.split('\t')[0]:l.rstrip('\n') for l in sys.stdin if l.strip()}
for f in glob.glob('res[0-9].tsv'):
  o=[]
  for l in open(f):
    n=l.split('\t')[0]
    if n in new: o.append(new.pop(n)+'\n')
    else: o.append(l)
  open(f,'w').writelines(o)
if new: open('res0.tsv','a').writelines(v+'\n' for v in new.values()); print('added',list(new))
