src=open('/tmp/claude-0/-home-user-velt/6ae774bd-ea9c-5f3b-8270-3e012a955150/scratchpad/live.py').read().split("live(no,'stub0')")[0]; exec(src)
def mods(o,k=9): c=collections.Counter('/'.join(v[0].split('/')[:-1]) for v in o.values()); return c
sq='import { open } from "velt/db/sqlite";\n'
def one(name,s,d='st/chat'):
    live(s,name+'0') ; o=live(s+'// 2\n',name); c=mods(o); print('    regex',c['std/text/regex'],' fetch client',c['std/net/http/fetch/client'],' inflate',c['std/compress/inflate'],' std total',sum(n for m,n in c.items() if m.startswith('std')),flush=True); return o
o=one('sq_open',sq+'const db = open(":memory:");\ndb.close();\nconsole.log("ok");\n')
i=next((x for x in o if o[x][0].startswith('std/text/regex')),None); L=list(o); 
if i: p=L.index(i); print('\n'.join(f'{o[x][0]} {o[x][1].split("::")[-1]} [{o[x][2]}] <- {o.get(o[x][3],("?","?"))[1]}' for x in L[max(0,p-14):p+6]))
one('hello','console.log("x");\n'); one('err','class A extends Error { code = "x"; }\nfunction f(n: number) { if (n > 1) { throw new A("m"); } }\ntry { f(2); } catch (e) { console.log(e.message); }\n'); one('ffi','import { Ptr, readCString } from "velt/ffi";\nconsole.log("x");\n')
one('http','import { serve } from "http-server";\nconst s = await serve({ port: 0 }, (r) => new Response("x"));\nconsole.log(s.port);\n')
