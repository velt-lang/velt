import socket
s=socket.socket(); s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); s.bind(("127.0.0.1",18573)); s.listen()
while True:
    c,_=s.accept(); d=c.recv(2000)
    c.sendall(b"HTTP/1.1 200 \r\nContent-Length: 2\r\nx-a: d\xe5\r\nConnection: close\r\n\r\nhi"); c.close()
