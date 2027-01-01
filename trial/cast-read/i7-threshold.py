from pathlib import Path
import os,subprocess
B=Path(os.environ['D'])/'issue7673'
out=B/'threshold'
out.mkdir(exist_ok=True)
for suite in ['fan','tuple']:
    src=(B/suite/'fan64-dyn.velt').read_text()
    for n in (1,5,64,65,66):
        for bad in (False,True):
            s=src[:src.index('  send')] + ''.join('  send({ x%d: x });\n'%i if suite=='fan' else f'  send<[T, {i}]>([x, {i}]);\n' for i in range(n)) + src[src.index('}\n\nasync function main'):]
            if bad: s=s.replace('fan(1)','fan(jobs[0])')
            p=out/f'{suite}-{n}-{bad}.velt'
            p.write_text(s)
            results=[]
            for side in ['v4','fixed']:
                env=dict(os.environ,VELT_HOME=str(B/(side+'-home')),VELT_STD=str(B/'base/std'),VELT_CACHE_WARM='off')
                log=out/(side+'-'+p.stem+'.log')
                with log.open('wb') as f:
                    r=subprocess.run(['timeout','-k','5','60',str(B/side/'velt'),'check',str(p)],env=env,stdout=f,stderr=f,start_new_session=True)
                assert r.returncode==0 or (r.returncode==1 and 'must stay on the task' in log.read_text()), log
                results.append(r.returncode)
            print(p.stem,*results,flush=True)
