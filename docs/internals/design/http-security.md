# Known HTTP security problems

The kinds of problems found in HTTP servers and clients, what Velt's do about each, and the test that
shows it. The CVEs are examples of the kind in other implementations, by their published
descriptions; none of them is Velt's. **Open** marks what is not handled yet (#6192).

The code: the server is `packages/http-server` (HTTP/1.1 in `src/http1`, HTTP/2 in `src/h2`), the
client is `std/net/http/fetch/client`. Test files without a directory are in
`packages/http-server/tests`, and `fetch/…` in `tests/std/fetch`. Node 22 is the reference for what
is refused; the tests say where Velt differs.

A change to a parser keeps to three rules:

- What RFC 9112 does not allow is refused, not repaired: a proxy in front may repair it another way.
- A refused request ends its connection. A test sends a second request behind every malformed one and
  expects one answer.
- Text that becomes part of a head is checked where it is written, not where it comes from.

## Where a request or response ends

| Kind | Known from | Velt | Tests |
|---|---|---|---|
| `Content-Length` with `Transfer-Encoding` | CVE-2019-20445 (Netty) | 400; `fetch`: `EPROTO` | `framing`, `fetch/wire`, `fetch/strict` |
| Two `Content-Length`s | CVE-2019-20445 (Netty) | 400, also when equal; `fetch` takes equal ones | `framing`, `fetch/strict` |
| `Content-Length` lists, signs, hex, other digits | CVE-2018-7159 (Node) | 400; `fetch`: `EPROTO` | `malformed`, `fetch/strict` |
| `Content-Length` past 64 bits | | 413; `fetch`: `EPROTO` | `malformed`, `fetch/strict` |
| A `Transfer-Encoding` that is not quite `chunked` | CVE-2019-15605, CVE-2022-32213 (Node), CVE-2022-1705 (Go), CVE-2019-18277 (HAProxy) | 400, or 501 for another coding before `chunked` | `framing`, `malformed` |
| Two `Transfer-Encoding`s | CVE-2020-8287 (Node) | read as one list; `chunked` twice is 400 | `framing` |
| A space before the colon, or before the name; a folded line | CVE-2021-22959, CVE-2022-32215, CVE-2024-27982 (Node), CVE-2020-7238 (Netty) | 400; `fetch`: `EPROTO` | `framing`, `malformed`, `fetch/strict` |
| Lines ended by LF or CR alone | CVE-2022-32214, CVE-2022-35256, CVE-2023-30589 (Node), CVE-2025-22871 (Go) | 400, in the head, chunk lines and trailers; `fetch`: `EPROTO` | `framing`, `malformed`, `fetch/strict` |
| Chunk sizes with `0x`, `_`, a sign, or past 64 bits | CVE-2013-2028 (nginx) | 400; `fetch`: `EPROTO` | `malformed`, `fetch/strict` |
| Malformed chunk extensions, line ends in quoted ones, whitespace after the size or around `;` and `=` | CVE-2021-22960 (llhttp) | 400; `fetch`: `EPROTO` | `malformed`, `fetch/strict` |
| Something other than fields after the last chunk | | 400; `fetch`: `EPROTO` | `malformed`, `fetch/strict` |
| A body the handler leaves unread | CVE-2022-41721 (Go's h2c) | skipped before the next request, else the connection closes | `framing`, `streams` |
| Bytes after a response, taken for the next one's answer | | the connection is not used again | `fetch/strict` |

## What a request names

| Kind | Known from | Velt | Tests |
|---|---|---|---|
| No `Host`, two, or one with a path, a query or userinfo | | 400; HTTP/2: two or a malformed one reset the stream | `framing`, `h2/protocol` |
| An empty `Host`, after which a URL's path would give the host | | the URL's host is `localhost` | `url`, `h2/standard` |
| A `host` field beside another `:authority` (HTTP/2) | | the stream is reset (RFC 9113 §8.3.1) | `h2/protocol` |
| A target that is not a path, a URL, `*` or a CONNECT's `host:port` with a port up to 65535 | | 400, so it cannot change the host of `req.url` | `url` |
| A URL as target with another `Host` | | the URL's host counts, also as the `host` header (RFC 9112 §3.2.2) | `url` |
| `#`, or bytes past ASCII, in a target | CVE-2023-45539 (HAProxy) | 400; HTTP/2: the stream is reset | `url`, `h2/protocol` |
| Paths out of the served folder | CVE-2017-14849 (Node), CVE-2021-41773 (Apache) | `..`, encoded separators, NUL, symlinks, dotfiles and Windows names are refused | `files` |

## What a program writes

| Kind | Known from | Velt | Tests |
|---|---|---|---|
| Line ends in response headers, content types, redirects, trailers | CVE-2016-2216 (Node) | `TypeError`, or a 500 from `serve` | `injection`, `responses`, `h2/trailers` |
| Line ends in a reason phrase | CVE-2016-5325 (Node) | the server sends the status's own | `injection` |
| Line ends in cookies | | `TypeError` | `injection`, `fetch/cookie` |
| Line breaks in Server-Sent Events | CVE-2026-29085 (Hono) | another `data:` line; `TypeError` in an event's name or id | `injection` |
| Line ends in a request's headers, `host`, content type or URL | CVE-2022-31150, CVE-2022-35948, CVE-2023-23936 (undici), CVE-2023-29406 (Go), CVE-2019-9740 (Python) | `EINVAL`; a URL's are removed, as the URL standard says | `fetch/strict` |
| A method that is more than a token | | `EINVAL` | `fetch/strict` |
| Line ends and quotes in multipart names | | escaped | `fetch/bodies` |
| A multipart boundary that can be guessed | CVE-2025-22150 (undici), CVE-2025-7783 (form-data) | from the OS's random numbers | none: a run cannot show where a number is from |
| Credentials sent along on a redirect to another origin | CVE-2022-31151, CVE-2023-45143, CVE-2024-24758 (undici), CVE-2023-45289 (Go) | `authorization`, `cookie` and `proxy-authorization` are dropped | `fetch/strict` |

## What a client can use up

| Kind | Known from | Velt | Tests |
|---|---|---|---|
| Large heads | CVE-2018-12121 (Node) | 16 KiB and 100 headers, then 431 | `framing` |
| Heads and bodies that arrive slowly | CVE-2007-6750 (Apache), CVE-2018-12122 (Node) | a time limit for each, then 408 | `connections` |
| Large bodies | | 8 MiB, then 413 | `handlers`, `injection` |
| A client that does not read its response | CVE-2019-9517, CVE-2019-9511 (HTTP/2) | `writeTimeout`: 60 s without the peer acknowledging a byte, then the connection closes; HTTP/2: the stream is reset | `write_timeout` |
| Endless chunk extensions and trailers | CVE-2023-39326 (Go), CVE-2024-22019 (Node) | 4 KiB a line, and 16 KiB of a body's lines beyond what its data accounts for (Go's rule), then 413; `fetch`: the same for extensions, 400 KiB of trailers, then `EPROTO` | `malformed`, `fetch/strict` |
| Keys chosen to collide in a map | CVE-2011-4815 (Ruby), CVE-2017-11499 (Node) | a map whose keys pile up places them by a secret of its own | `std/lang/map/spread` |
| Many multipart parts, long boundaries | CVE-2023-24998 (Commons FileUpload) | parts have no limit of their own: 8 MB of the smallest take 0.2 s and 42 MB; a boundary has at most 70 characters (RFC 2046) | `fetch/bodies` |
| Many connections | | **Open**: no limit to set | |
| Bodies that decompress to far more | | the server decompresses none; `maxOutputLength` in `velt/compress`; `fetch` has no limit, as in Node | golden `std/compress_max_output` |

## HTTP/2

| Kind | Known from | Velt | Tests |
|---|---|---|---|
| Streams opened and reset | CVE-2023-44487 | GOAWAY | `h2/limits` |
| CONTINUATION frames without end | CVE-2023-45288 (Go), CVE-2024-27316 (Apache) | GOAWAY | `h2/protocol` |
| Empty DATA frames | CVE-2019-9518 | GOAWAY | `h2/limits` |
| Floods of PING and SETTINGS whose answers are not read | CVE-2019-9512, CVE-2019-9515 | nothing more is read while 1 MB waits, then `writeTimeout` | `h2/floods` |
| Floods of PRIORITY | CVE-2019-9513 | ignored | `h2/floods` |
| Resets a client provokes; empty header names | CVE-2019-9514, CVE-2025-8671, CVE-2019-9516 | GOAWAY | `h2/floods` |
| SETTINGS with many entries | CVE-2020-11080 | a new window is applied once a frame | `h2/floods` |
| Header blocks that decode to far more | CVE-2016-6581 (hpack) | 431 past 16 KiB decoded; the table has 4 KiB | `h2/floods` |

## WebSocket

| Kind | Known from | Velt | Tests |
|---|---|---|---|
| Frames that break the rules: unmasked, control frames too long or in pieces, reserved bits, invalid UTF-8 | | the connection closes with 1002 or 1007 | `std/net/websocket/protocol` |
| Messages too long, in one frame or in many | | 64 MiB, then 1009 | `std/net/websocket/protocol` |
| A page of another origin that connects with the user's cookies | CVE-2024-26135 (MeshCentral) | left to the handler, which has the `Origin` header, as in Node's `ws` | `websocket/accept` |
