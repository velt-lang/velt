# Opens N keep-alive connections to 127.0.0.1:PORT, sends one GET /plaintext on each, reads the
# response, and holds them open until stdin closes. Prints "ready <held> reset <n>" once all
# answered (a connection the server closed is dropped and counted).
import socket, sys

port, n = int(sys.argv[1]), int(sys.argv[2])
socks, reset = [], 0
req = b"GET /plaintext HTTP/1.1\r\nHost: localhost\r\nAccept: */*\r\n\r\n"
for i in range(n):
    try:
        s = socket.create_connection(("127.0.0.1", port), timeout=60)
        s.sendall(req)
        got = b""
        while b"Hello, World!" not in got:
            chunk = s.recv(4096)
            if not chunk:
                raise ConnectionResetError("closed")
            got += chunk
        socks.append(s)
    except OSError:
        reset += 1
print("ready", len(socks), "reset", reset, flush=True)
sys.stdin.read()
