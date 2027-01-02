import subprocess,json,sys
def run(text):
    p=subprocess.Popen([sys.argv[1],'lsp'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
    def s(o): b=json.dumps(o).encode(); p.stdin.write(b'Content-Length: %d\r\n\r\n'%len(b)+b); p.stdin.flush()
    u='file:///tmp/small/main.velt'
    s(dict(jsonrpc='2.0',id=1,method='initialize',params=dict(capabilities={}))); s(dict(jsonrpc='2.0',method='initialized',params={}))
    s(dict(jsonrpc='2.0',method='textDocument/didOpen',params=dict(textDocument=dict(uri=u,languageId='velt',version=1,text=text))))
    l=text.count('\n'); s(dict(jsonrpc='2.0',id=2,method='textDocument/completion',params=dict(textDocument=dict(uri=u),position=dict(line=l,character=5))))
    while 1:
        n=0
        while 1:
            h=p.stdout.readline().strip()
            if not h: break
            if h.lower().startswith(b'content-length'): n=int(h.split(b':')[1])
        m=json.loads(p.stdout.read(n))
        if m.get('id')==2: break
    p.kill(); r=m.get('result'); r=r.get('items') if isinstance(r,dict) else r
    print(repr(text),len(r or []),'items',(r or [{}])[0].get('label'), m.get('error'))
run('const face = "a";\nface.'); run('const face = "a";\nconsole.log(face);\nface.')
