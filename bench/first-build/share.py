"""share.py <program.vir> <warm.vir>...: share of the program's lowered lines whose function one of the warm ones has with the same code"""
import sys; src=open('/home/user/b/vd/cmp.py').read().split("A,B=load")[0]; exec(src)
P=load(sys.argv[1]); W=[load(f) for f in sys.argv[2:]]; tot=sum(n for _,n in P.values())
hit=lambda ws: sum(n for k,(t,n) in P.items() if any(w.get(k,('',0))[0]==t for w in ws))
print(sys.argv[1].split('/')[-1],'lines',tot,'| found: '+', '.join(f'{f.split("/")[-1]} {100*hit([w])/tot:.0f} %' for f,w in zip(sys.argv[2:],W)),f'| together {100*hit(W)/tot:.0f} %')
