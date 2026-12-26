# netm.py <name>: join main's column of net-dtrc.txt with the new run of <name>
import sys
m={l.split('|')[0]:l.split('|',2)[1] for l in open('/home/user/build/r10/net-dtrc.txt')}
o=[l.rstrip('\n').split('|',1) for l in open(f'/home/user/build/r10/netone-{sys.argv[1]}.txt')]
open(f'/home/user/build/r10/net-{sys.argv[1]}.txt','w').writelines(f'{p}|{m[p]}|{r}\n' for p,r in o)
