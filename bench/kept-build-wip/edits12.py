"""edits12.py <layout> <units> <home>: 14 ordinary edits of http_hello, each from the same state: which go warm, compared with a cold build"""
import os,re,subprocess,sys
D=os.environ['TRIAL']; K,U,H=sys.argv[1:4]; Z=D+'/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig'
E=dict(PATH=os.environ['PATH'],HOME=H,TMPDIR=D+'/tmp',VELT_ZIG=Z,VELT_NATIVE_FROM_SOURCE='1',VELT_UNITS=U,VELT_DEV_VERIFY='1'); w=D+'/k1/http_hello'; s=open(w+'/first.txt').read()
R='    return new Response("Hello, World!");\n'; A='    counter.add(1);\n'; M='async function main() {\n'
ED=[('another text',[('"Hello, World!");\n  });','"Hi, World!");\n  });')]),
('another number',[('port: 8080','port: 8090')]),
('a log line',[(A,A+'    console.log("a request");\n')]),
('another condition',[('.pathname == "/json"','.pathname == "/data"')]),
('a variable, used',[(R,'    const name = "you";\n    return new Response("Hello, " + name);\n')]),
('an if with an early return',[(R,'    if (counter.get() > 1000) {\n      return new Response("enough");\n    }\n'+R)]),
('a field more in the answer',[('hits: counter.get() }','hits: counter.get(), ok: true }')]),
('a status code',[(R,'    return new Response("Hello, World!", { status: 201 });\n')]),
('a header read',[(A,A+'    console.log(req.headers.get("host") ?? "none");\n')]),
('a string method new to it',[(A,A+'    console.log(req.method.toLowerCase());\n')]),
('a loop over an array',[(A,A+'    for (const n of [1, 2, 3]) {\n      console.log(n);\n    }\n')]),
('a new function, called',[(M,'function greet(name: string): string {\n  return "Hello, " + name;\n}\n\n'+M),(R,'    return new Response(greet("you"));\n')]),
('a comment between functions',[(M,'// Starts the server.\n'+M)]),
('a new import, used',[('import { serve } from "http-server";\n','import { serve } from "http-server";\nimport { basename } from "velt/path";\n'),(A,A+'    console.log(basename("/a/b"));\n')])]
warm=0
for i,(n,rs) in enumerate(ED):
    t=s
    for a,b in rs: assert t.count(a)==1,(n,a,t.count(a)); t=t.replace(a,b)
    open(f'{w}/ed{i}.txt','w').write(t); open(w+'/main.velt','w').write(s)
    q=subprocess.run([f'{D}/pk/{K}/bin/veltc','build','main.velt','-o','app'],cwd=w,env=dict(E,VELT_KEPT_EXE=f'main.velt=ed{i}.txt'),capture_output=True,text=True)
    o=q.stdout; m=re.search(r'warm \((.*?)\): ([\d.]+) ms',o); r=re.search(r'REFUSED after [\d.]+ ms: (.*)',o); x=re.search(r'stopped: (.*)',o)
    if m: warm+=1
    print(f"{i+1:2} {n:30} "+(f"warm {m.group(2)} ms, {m.group(1)[:90]}, {'RIGHT' if 'RIGHT' in o else 'WRONG '+o[o.find('WRONG'):][:200]}" if m else f"built anew: {(r or x).group(1)[:150]}" if r or x else 'nothing: '+(o+q.stderr)[-300:]),flush=True)
print(f'{warm} of {len(ED)} warm ({U})')
