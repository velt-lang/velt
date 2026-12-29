"""From the parent of train-prices. Checks that sources agree and prints raw counts and percentages."""
import re
from pathlib import Path
from statistics import median
import subprocess as sp
def get(path,regexp):
    s=path.read_text()
    m=re.findall(regexp,s,re.M)
    assert len(m)==1,(path,m)
    return int(m[0])
def ratio(row):
    a,b=row
    return f'{a} {b} {100*(b-a)/a:+.3f}%'
def text(path):
    out=sp.check_output(['size','-A',path],text=True)
    return int(re.search(r'^\.text\s+(\d+)',out,re.M)[1])
for suite,dirs in [
        (['hello','server','json','page'],['train-prices/base','train-prices/head']),
        (['w_casthot','w_castslot','w_anyslot','any_subclass_calls'],['train','candidate'])]:
    for case in suite:
        for back in ['cranelift','llvm']:
            tag=case+'-'+back
            paths=[Path(d)/tag for d in dirs]
            if not all(p.is_file() for p in paths):
                print(tag,'pending')
                continue
            print(tag,'file',ratio([p.stat().st_size for p in paths]),'text',ratio([text(p) for p in paths]))
            ins=r'^icount (\d+) instructions$'
            if dirs[0]=='train':
                print('  run',ratio([get(Path(str(p)+'-count.err'),ins) for p in paths]))
            else:
                print('  build',ratio([get(p.with_suffix('.log'),ins) for p in paths]),'lines',[get(p.with_suffix('.log'),r'^velt: (\d+) std lines loaded$') for p in paths])
                if case!='page':
                    reps=5 if case=='server' else 1
                    print('  run',ratio([median([get(Path(str(p)+f'-{i}.err'),ins) for i in range(reps)]) for p in paths]))
