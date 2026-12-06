# keepalive.py <port> <path> <n>: n GET requests of <path> on one keep-alive connection, one at
# a time, each response read whole (Content-Length or chunked) before the next request is sent
# (bench/http/count.sh's `seq` mode, where ab is not installed). The request head is the one
# oha sends (four lines, about 85 bytes). The responses must be 200s.
import socket
import sys

port, path, n = int(sys.argv[1]), sys.argv[2], int(sys.argv[3])
req = (
    "GET %s HTTP/1.1\r\nhost: 127.0.0.1:%d\r\naccept: */*\r\nuser-agent: oha/1.4.6\r\n\r\n"
    % (path, port)
).encode()
s = socket.create_connection(("127.0.0.1", port))
s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
buf = b""


def more():
    global buf
    data = s.recv(65536)
    if not data:
        sys.exit("connection closed")
    buf += data


def take_line():
    global buf
    while b"\r\n" not in buf:
        more()
    line, buf = buf.split(b"\r\n", 1)
    return line


for _ in range(n):
    s.sendall(req)
    while b"\r\n\r\n" not in buf:
        more()
    head, buf = buf.split(b"\r\n\r\n", 1)
    lines = head.split(b"\r\n")
    if not lines[0].startswith(b"HTTP/1.1 200"):
        sys.exit("not a 200: %r" % lines[0])
    fields = {}
    for line in lines[1:]:
        name, _, value = line.partition(b":")
        fields[name.strip().lower()] = value.strip()
    if fields.get(b"transfer-encoding", b"").lower() == b"chunked":
        while True:
            size = int(take_line().split(b";")[0], 16)
            while len(buf) < size + 2:
                more()
            buf = buf[size + 2 :]
            if size == 0:
                break
    else:
        length = int(fields.get(b"content-length", b"0"))
        while len(buf) < length:
            more()
        buf = buf[length:]
s.close()
