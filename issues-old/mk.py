import sys,os,re
for m in re.finditer(r'^@@ (\d+) (\S+)\n(.*?)(?=^@@ |\Z)',open(sys.argv[1]).read(),re.S|re.M):
  n,p,b=m.groups();os.makedirs(f'progs/{n}',exist_ok=True);f=f'progs/{n}/{p}'+('' if '.' in p else '.velt');open(f,'w').write(b);print(f)
