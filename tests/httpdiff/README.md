# The HTTP/1.1 server against Node's

`run.sh [<rounds> [<seed>]]` sends damaged requests to a server of `packages/http-server` and to
Node's `http.createServer`, each followed by whole requests on the same connection, and compares what
the two read. Where they end a request at different bytes, one of them would take a part of a body for
the next request: that is what a proxy in front of a server can be made to disagree with it on. Needs
Node 22. The nightly run takes the day as its seed; a seed that failed can be run again.

It fails when both take a request and read it differently, or when Node refuses one that Velt takes.
Velt may refuse more than Node. What is meant to differ:

- A method Node doesn't know: Velt gives any token to the handler. Not where both took a request before it
  and read that differently: the rest of a body looks like a method too.
- `Transfer-Encoding` or `Content-Length` in the trailers: Velt gives them as trailers, which frame
  nothing; Node refuses the request.
- HTTP/1.0: Velt closes the connection after requests Node keeps it open for.
- A target whose scheme has capitals (`hTtp://`): Velt reads its path, Node's `req.url` is as sent.

`packages/http-server/tests` has a test for each kind of framing, named after it.
