import subprocess,os,re,sys
D='/home/user/b9'; 
def cnt(src,name,layout='trial4',d='st/chat'):
    f=f'{D}/{d}/bis_{name}.velt'; open(f,'w').write(src); e={x:os.environ[x] for x in ('PATH','VELT_ZIG')}; e.update(HOME=D+'/u/trial3',VELT_NATIVE_FROM_SOURCE='1',VELT_SEMA_TIMINGS='1',VELT_UNITS='off')
    q=subprocess.run([f'{D}/pk/{layout}/bin/velt','check',f],env=e,capture_output=True,text=True); os.replace(f,f'{D}/tmp/bis_{name}.velt')
    s=q.stderr.split('velt-sema: totals')[-1]; g=lambda k:(re.findall(r'velt-sema:   '+k+r' +([\d.]+) ms  x(\d+)',s) or [('0','0')])[0]
    a,b,c=g('bodies: std'),g('bodies: packages'),g('check'); print(f'{name:34} std bodies {a[1]:>5} ({a[0]:>6} ms)  packages {b[1]:>4} ({b[0]:>6} ms)  check {c[0]:>7} ms  rc {q.returncode}',flush=True)
    if q.returncode: print('   ',[l[:200] for l in q.stderr.splitlines() if 'error' in l][:2])
if __name__=='__main__':
    full=open(D+'/st/chat/server.velt').read(); cnt(full,'whole')
    sq='import { open, Database } from "velt/db/sqlite";\n'
    cnt('console.log("x");\n','hello'); cnt(sq+'const db = open(":memory:");\ndb.close();\nconsole.log("ok");\n','sqlite: open, close')
    cnt(sq+'const db = open(":memory:");\ndb.exec("create table t(a integer)");\nconsole.log("ok");\n','sqlite: exec')
    cnt(sq+'type Row = { id: i64; user: string };\nconst db = open(":memory:");\nconst q = db.prepare("select 1 as id, \'a\' as user");\nconsole.log(q.all<Row>().length);\n','sqlite: prepare, all of a type')
