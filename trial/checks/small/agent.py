import sys,json,subprocess,time,os,socket,random
def http(o,cwd,want):
    q=subprocess.Popen([o],cwd=cwd,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    try:
        for i in range(200):
            try: socket.create_connection(('127.0.0.1',3000)).close(); break
            except OSError: time.sleep(.02)
        c=socket.create_connection(('127.0.0.1',3000)); c.setsockopt(6,1,1); buf=b''; b=time.perf_counter()
        for i in range(5000):
            c.sendall(b'GET / HTTP/1.1\r\nHost: a\r\n\r\n')
            while b'\r\n\r\n' not in buf: buf+=c.recv(4096) or 1/0
            h,buf=buf.split(b'\r\n\r\n',1); n=int([l.split(b':')[1] for l in h.lower().split(b'\r\n') if l.startswith(b'content-length')][0])
            while len(buf)<n: buf+=c.recv(4096) or 1/0
            assert h.startswith(b'HTTP/1.1 200') and want.encode() in buf[:n],(h,buf); buf=buf[n:]
        c.close(); return (time.perf_counter()-b)*1000
    finally: q.kill(); q.wait()
for l in sys.stdin:
    m=json.loads(l)
    if 'http' in m: a={'ms':http(m['http'],m['cwd'],m['want']),'rc':0,'out':''}
    else:
        b=time.perf_counter(); q=subprocess.run(m['argv'],cwd=m['cwd'],capture_output=True,text=True,stdin=subprocess.DEVNULL); a={'ms':(time.perf_counter()-b)*1000,'rc':q.returncode,'out':q.stdout[-600:],'err':q.stderr[-1500:]}
    left=0
    while True:
        n=[p for p in os.listdir('/proc') if p.isdigit() and int(p)!=os.getpid() and os.path.exists(f'/proc/{p}/exe') and (lambda x:x.startswith('/srv/other/tc/'))(os.readlink(f'/proc/{p}/exe') if os.access(f'/proc/{p}/exe',os.R_OK) else '')]
        if not n or left>100: break
        left+=1; time.sleep(.02)
    a['waited']=left; print(json.dumps(a),flush=True)
