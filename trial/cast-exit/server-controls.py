"""Count the local HTTP exchange, including startup, from the train-prices directory."""
from pathlib import Path
import random, re, statistics, subprocess, os
assert os.environ["VELT_THREADS"]=='2'
rng=random.Random(632)
out=Path('server-controls')
out.mkdir()
for back in ['cranelift','llvm']:
    tag='server-'+back
    ref=Path('base',tag+'-0.out').read_bytes()
    libs={'a':'base','b':'base','c':'head'}
    for k,src in libs.items():
        dest=out/(tag+k)
        dest.write_bytes(Path(src,tag).read_bytes())
        dest.chmod(0o755)
    turns={k:[] for k in libs}
    for i in range(41):
        order=list(libs)
        rng.shuffle(order)
        for k in order:
            r=subprocess.run(['timeout','-k','5','30',os.environ['ICOUNT'],str(out/(tag+k))],capture_output=True,check=True)
            assert r.stdout==ref
            turns[k].append(int(re.fullmatch(rb'icount (\d+) instructions\s*',r.stderr)[1]))
    for k,v in turns.items():
        (out/(tag+k+'.counts')).write_text('\n'.join(map(str,v)))
        print(tag,k,statistics.median(v),min(v),max(v))
