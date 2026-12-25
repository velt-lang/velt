# `velt/net/http/server/websocket`

`import { isWebSocketRequest, upgradeWebSocket, acceptWebSocket } from "velt/net/http/server/websocket"`.
Accepting WebSockets (RFC 6455) on the server: each is a
[velt/net/websocket](https://veltlang.com/docs/std/net/websocket/) `WebSocket` (sending, receiving, topics) once
its handshake is answered, over an HTTP/1.1 `Upgrade`
([`upgradeConnection`](../README.md#upgradeconnectionreq-protocol-headers)) or, over HTTP/2, the
extended CONNECT of RFC 8441 (the socket then runs on that one stream).

- `isWebSocketRequest(req: Request): bool`.
- `upgradeWebSocket(req: Request): WebSocketUpgrade { socket: WebSocket; response: Response }`:
  return `response` (a `101`) from the handler and use `socket` from a spawned task. Throws
  `IoError` "EINVAL" if `req` is not an upgrade request.
- `acceptWebSocket(req: HttpRequest, res: HttpResponse): WebSocket | null`: the same on a
  [`serveHttp`](serve-http.md) server: answers the `101` itself and returns the socket
  (with the frames the client sent along with the request). A request that is not a valid
  handshake (RFC 6455 §4.2.1: `GET`, HTTP/1.1, `Upgrade: websocket`, `Connection: upgrade`,
  `Sec-WebSocket-Version: 13`, a `Sec-WebSocket-Key` of 16 base64-encoded bytes) is answered
  there, as RFC 6455 §4.2.2 allows: 426 with `Sec-WebSocket-Version: 13` when it is not an
  upgrade or asks for another version, else 400 (the `ws` package answers 400 to another
  version and 405 to another method); it then returns null. Throws `IoError`
  "EINVAL" if a response was started.

On the server side the socket works once the handler has returned the `101`: a `send` before
that is queued and goes out right after the response, in order, and a `receive` waits for it.

The messages end (`receive` gives null, a `for await` loop is over) when the client closes the
connection, when it breaks (the client reset it or vanished, or a TLS stream was cut off or damaged),
and when a client's frame breaks the protocol, after it was answered with a close frame. None of them
throws; `ws.closeCode` and `ws.closeReason` say why, as in JavaScript's `CloseEvent` (1006: it broke).
A `send` or `subscribe` on a connection that isn't open any more does nothing, as in JavaScript, so a
client that leaves while the handler works on its message needs no `catch`. A loop that sends and
doesn't receive asks `ws.closeCode`: `while (ws.closeCode == 0) { await ws.send(…); … }`.
Call `close()` after the loop all the same: it releases the connection and leaves its topics (one that
broke has done both already, except over HTTP/2, where the end of the stream is all the socket sees).

A handler that throws or panics after it accepted a WebSocket (`acceptWebSocket` in a
`serveHttp` handler, `upgradeWebSocket` in a `serve` one) gets its socket closed with code 1011
(internal error), after what it had queued, so the client is not left waiting on a connection
nobody serves; the server keeps serving the others. (A task the handler `spawn`s and that throws
ends the program, as an uncaught error does in Node, so it closes its sockets too.)

A chat room: every message a client sends goes to everyone else in the room.

```ts
import { serve } from "velt/net/http/server";
import { WebSocket } from "velt/net/websocket";
import { isWebSocketRequest, upgradeWebSocket } from "velt/net/http/server/websocket";

async function member(ws: WebSocket): Promise<void> {
  await ws.subscribe("room");
  for await (const m of ws) {
    ws.publish("room", m.text);
  }
  await ws.close();
}

async function main() {
  const server = await serve({ port: 0 }, async (req: Request): Promise<Response> => {
    if (!isWebSocketRequest(req)) {
      return new Response("chat room", { status: 400 });
    }
    const up = upgradeWebSocket(req);
    spawn(member(up.socket));
    return up.response;
  });
  console.log(`listening on ${server.port}`);
  await server.shutdown();
}
```

## Origin

A browser opens a WebSocket to any site a page asks for, sends that site's cookies with the
handshake, and does not apply the same-origin policy to it. A WebSocket that trusts the
user's cookies alone lets any other web page act as that user (cross-site WebSocket
hijacking). What the browser does send is the page's origin in an `Origin` header, which a
page cannot change. `acceptWebSocket` and `upgradeWebSocket` do not check it, as the `ws`
package (Node) and Bun don't: which origins may connect is the application's decision (Go's
gorilla/websocket refuses another origin than the request's host by default). Check it in the
handler before accepting:

```ts ignore
const ALLOWED = ["https://app.example"];

// on a serveHttp server
const origin = req.header("origin");
if (origin != null && !ALLOWED.includes(origin)) {
  res.status(403);
  res.send("this origin may not open a WebSocket here");
  return;
}
const ws = acceptWebSocket(req, res);

// on a serve server
const origin = req.headers.get("origin");
if (origin != null && !ALLOWED.includes(origin)) {
  return new Response("this origin may not open a WebSocket here", { status: 403 });
}
const up = upgradeWebSocket(req);
```

- Compare the whole origin: scheme, host and port (`https://app.example:8443` and
  `http://app.example` are other origins). A page in a sandboxed frame or opened from a file
  sends `Origin: null`; refuse it unless you mean to allow it.
- The check protects users' browsers, not the server: a program that is not a browser sends any
  `Origin` it likes, or none, so the check is no authentication. Above, a handshake with no
  `Origin` is let through for such clients; refuse it too if only browsers should connect.

## Dead clients

A client that disappears without a close frame (a dropped network, a sleeping laptop, a killed
process behind a NAT) would hold its socket until TCP gives up, which can take hours. The server
pings a WebSocket nothing arrived from for `webSocketPingInterval` milliseconds (30000), which a
live client answers with a pong, and closes one nothing arrived from (no pong, no message) for
`webSocketIdleTimeout` milliseconds (120000, Bun's `idleTimeout`) with close code 1001 (going
away), or cuts the connection if the close frame cannot be sent. The handler sees it as a
client's close: its `receive` returns null. `0` turns either off. Bun pings at half its timeout
and drops the connection without a close frame; `ws` (Node) leaves pinging to the application.

- One timer per server checks every WebSocket once a tick (the ping interval, or a quarter of the
  idle timeout if shorter), so a client is closed up to a tick after its time; what arrives
  costs no more than a flag set per read.
- Silence counts while the socket is being read (a `receive` waits on it): a socket the server
  only sends on is pinged but not closed, since nothing reads its pongs.
- The server's keep-alive stops once its connections have ended (after `shutdown()`): a socket a
  spawned task still uses then is no longer watched.
- `WebSocketKeepAlive` in [velt/net/websocket](https://veltlang.com/docs/std/net/websocket/) does
  the same for any socket, a client's too (`add(ws)`, `stop()`).
