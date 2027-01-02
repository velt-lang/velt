import json,glob
c={n:(k,t) for n,k,t in json.load(open('cls.json'))}
done={int(l.split('\t')[0]) for l in open('res0.tsv')}
skip={6244,6245,6246,6247,6248,5249,5228,5071,6782,6266}|{5758,5757,5486,5431,5279,5067,4576,4544}
keep={5332,5030,4394,4393,3828}
w=open('resL.tsv','w')
for n,(k,t) in c.items():
  if k=='READ' or n in done or n in skip or n in keep: continue
  w.write(f'{n}\tLATER\tby its title and label: {"speed, design, wish or chore" if k=="L1" else "tests, CI, speed, scheduling order or platform"}; no program run\t\n')
