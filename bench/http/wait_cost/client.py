#!/usr/bin/env python3
# client.py <port> <n> <pause_ms> [conns]: n GET /plaintext on `conns` keep-alive connections in
# turn, each sent `pause_ms` after the previous answer, so the server waits for every request.
import socket, sys, time
port, n, pause = int(sys.argv[1]), int(sys.argv[2]), float(sys.argv[3]) / 1000
conns = int(sys.argv[4]) if len(sys.argv) > 4 else 1
socks = [socket.create_connection(("127.0.0.1", port)) for _ in range(conns)]
req = b"GET /plaintext HTTP/1.1\r\nHost: x\r\n\r\n"
for i in range(n):
    s = socks[i % conns]
    time.sleep(pause)
    s.sendall(req)
    buf = b""
    while b"\r\n\r\n" not in buf:
        buf += s.recv(65536)
    head, rest = buf.split(b"\r\n\r\n", 1)
    length = int(head.lower().split(b"content-length: ")[1].split(b"\r\n")[0])
    while len(rest) < length:
        rest += s.recv(65536)
for s in socks:
    s.close()
