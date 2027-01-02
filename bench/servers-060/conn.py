"""conn.py <rounds> sides..: own memory of a resting connection (bytes): 2,000 opened, each used once, then quiet for 4 s"""
import sys,socket,ssl,time,statistics as st,random
sys.path.insert(0,'/root/r'); a=sys.argv; sys.argv=['rows.py']; import rows as r
N=2000; D={}
def one(kind,p):
    s=socket.create_connection(('127.0.0.1',p)); 
    if kind=='tls': s=r.CTX.wrap_socket(s)
    if kind=='ws': s.sendall(b'GET /ws HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n'); assert b' 101 ' in s.recv(4096); s.sendall(b'\x81\x82\0\0\0\0hi'); assert s.recv(100)[-2:]==b'hi'
    else: s.sendall(b'GET /plaintext HTTP/1.1\r\nHost: x\r\n\r\n'); assert b'200' in s.recv(4096)
    return s
for i in range(int(a[1])):
    for kind in('http','tls','ws'):
        for w in(1,3):
            for s in random.sample(a[2:],len(a)-2):
                q,p=r.start(s,'tls' if kind=='tls' else 'bench',w); time.sleep(.3); warm=[one(kind,p) for _ in range(50)]; time.sleep(.3); b=r.pss(q.pid)[1]
                c=[one(kind,p) for _ in range(N)]; busy=r.pss(q.pid)[1]; time.sleep(4); e=r.pss(q.pid)[1]; r.stop(q); D.setdefault((kind,w,s),[]).append(((busy-b)*1024/N,(e-b)*1024/N,b))
                for x in c+warm: x.close()
for k in sorted(D): print(*k,'just used %.0f, quiet %.0f bytes each; server with 50: own %d KB'%tuple(st.median(x[j] for x in D[k]) for j in range(3)))
