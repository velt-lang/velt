"""makes the programs and their edits: k1/<prog>/{main,...}, and e_<name>.velt texts"""
import os,shutil
D=os.environ['TRIAL']; T=D+'/kb'
hs='import type { Package } from "velt/package";\nexport const pkg: Package = { name: "w", version: "0.1.0", dependencies: { "http-server": { path: "%s/packages/http-server" } } };\n'%T
H=open(T+'/examples/http_hello.velt').read()
P={'hello':({'main.velt':'function greet(name: string): string {\n  return "hello " + name;\n}\n\nfunction main() {\n  const n = 41;\n  console.log(greet("you"), n);\n}\n'},
 [('text',[('"hello "','"hallo "')]),('number',[('n = 41','n = 1234')]),('line',[('  const n = 1234;\n','  const n = 1234;\n  console.log("a line more");\n')]),('line2',[('  return "hallo " + name;\n','  const upper = name.toUpperCase();\n  return "hallo " + upper;\n')]),('newfn',[('\nfunction main() {\n','\nfunction twice(x: string): string {\n  return x + x;\n}\n\nfunction main() {\n  console.log(twice("ab"));\n')])]),
 'http_hello':({'package.velt':hs,'main.velt':H},
 [('text',[('new Response("Hello, World!")','new Response("Hallo, World!")')]),('number',[('port: 8080','port: 8081')]),('line',[('    counter.add(1);\n','    counter.add(1);\n    console.log("a request");\n')]),('line2',[('    counter.add(1);\n','    counter.add(1);\n    const host = req.headers.get("host") ?? "none";\n    console.log(host);\n')]),('newfn',[('async function main() {\n','function twice(x: string): string {\n  return x + x;\n}\n\nasync function main() {\n  console.log(twice("ab"));\n')])])}
for p,(fs,ed) in P.items():
    w=f'{D}/k1/{p}'; shutil.rmtree(w,ignore_errors=True); os.makedirs(w)
    for f,t in fs.items(): open(f'{w}/{f}','w').write(t)
    s=fs['main.velt']; L=[]
    for n,rs in ed:
        for a,b in rs: assert s.count(a)==1,(p,n,a,s.count(a)); s=s.replace(a,b)
        open(f'{w}/{n}.txt','w').write(s); L.append(f'main.velt={n}.txt')
    open(f'{w}/list','w').write(';'.join(L)); open(f'{w}/first.txt','w').write(fs['main.velt'])
