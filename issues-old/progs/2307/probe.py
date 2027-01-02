import socket,sys
def send(port,req):
    s=socket.create_connection(("127.0.0.1",port),timeout=5); s.sendall(req.encode())
    try: d=s.recv(2000)
    except Exception as e: d=repr(e).encode()
    s.close(); t=d.decode(errors="replace"); print(repr(req.split("\r\n")[:3]), "->", t.split("\r\n")[0], "|", t.split("\r\n\r\n")[-1][:100])
port=int(sys.argv[1])
if sys.argv[2]=="host":
    for h in ["a b","[::1","x/../outside","evil/sub","x?y","x#y","ok"]:
        send(port,f"GET /f.txt HTTP/1.1\r\nHost: {h}\r\nConnection: close\r\n\r\n")
    send(port,"GET http://evil/f.txt HTTP/1.1\r\nHost: ok\r\nConnection: close\r\n\r\n")
else:
    for c in ["abc","-1","1x","+3","0"]:
        send(port,f"POST / HTTP/1.1\r\nHost: ok\r\nContent-Length: {c}\r\nConnection: close\r\n\r\n")
