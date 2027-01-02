import json,re
a=json.load(open('low.json'));out=[]
L=re.compile(r'^(perf|flaky|flake|ci|tests?|goldens?|bench|wish|design|proposal|tracking|build speed|build cache|build|units|opt|llvm|codegen|xtask|hir|scheduler|sched|std scheduler|gpu|ffi|docs?|registry|vpm|lint|nightly|link|cache warm|std cache|release|wasm\b.*|startup|start-up|velt fmt|fmt|c_headers|loader|executor in velt|the executor|main fails)\b|@gpu|\(tracking\)|flaky|yardstick|by units|handover|performance|faster|allocat|perf/|cost|slower|compile time|benchmark',re.I)
for i in sorted(a,key=lambda i:-i['number']):
  lab={l['name'] for l in i['labels']}; t=i['title']
  k=None
  if lab&{'kind:perf','kind:chore','kind:design','kind:feature'} and 'kind:bug' not in lab: k='L1'
  elif L.search(t): k='L2'
  out.append((i['number'],k or 'READ',t))
back={4425,3593,2917,2019,3049,1782,1480,2583,2552,4662,5128,2040,5116}
out=[(n,"READ" if n in back else k,t) for n,k,t in out]
json.dump(out,open('cls_low.json','w'))
import collections;print(collections.Counter(k for _,k,_ in out))
