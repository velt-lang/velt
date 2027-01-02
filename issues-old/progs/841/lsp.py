import json,subprocess,os,sys,time
W='/home/user/w'
env=dict(os.environ,VELT_HOME=W+'/vh',VELT_STD=W+'/sort/std')
d=os.path.dirname(os.path.abspath(sys.argv[0]))
src='type H = { "content-type": string };\nfunction f(h: H): string {\n  return h["content-type"];\n}\n'
path=d+'/h.velt'; open(path,'w').write(src); uri='file://'+path
p=subprocess.Popen([W+'/target/debug/velt','lsp'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,env=env)
def send(m):
    b=json.dumps(dict(jsonrpc='2.0',**m)).encode(); p.stdin.write(b'Content-Length: %d\r\n\r\n'%len(b)+b); p.stdin.flush()
def recv(i):
    while True:
        n=0
        while True:
            l=p.stdout.readline()
            if l in (b'\r\n',b''): break
            if l.lower().startswith(b'content-length'): n=int(l.split(b':')[1])
        m=json.loads(p.stdout.read(n))
        if m.get('id')==i and 'method' not in m: return m
send({'id':1,'method':'initialize','params':{'capabilities':{},'rootUri':'file://'+d}}); recv(1)
send({'method':'initialized','params':{}})
send({'method':'textDocument/didOpen','params':{'textDocument':{'uri':uri,'languageId':'velt','version':1,'text':src}}})
for i,(l,c) in enumerate([(0,14),(2,14)]):
    send({'id':2+i,'method':'textDocument/hover','params':{'textDocument':{'uri':uri},'position':{'line':l,'character':c}}})
    print(l,c,json.dumps(recv(2+i).get('result')))
p.kill()
