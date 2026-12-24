// Sends damaged HTTP/1.1 requests to a Velt server and to Node's, each followed by whole ones on the
// same connection, and compares what they read: `node compare.mjs <port> <rounds> <seed>` (run.sh).
// A request both take must end at the same byte, and one Node refuses must be refused, but for what
// `known` lists. Velt may refuse more. Exits 1 with the requests that differ.
import http from "node:http";
import net from "node:net";

const [port, rounds, seed] = process.argv.slice(2).map(Number);

const REQUESTS = [
  "GET /a?b=c HTTP/1.1\r\nHost: x\r\nAccept: */*\r\n\r\n",
  "GET http://y/a HTTP/1.1\r\nHost: x\r\n\r\n",
  "POST /a HTTP/1.1\r\nHost: x\r\nContent-Length: 11\r\n\r\nhello world",
  "POST /a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6;a=b\r\n world\r\n0\r\n\r\n",
  "POST /a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\nb\r\nhello world\r\n0\r\nX: y\r\n\r\n",
];
// What a change puts in: bytes the grammar turns on, and pieces of requests.
const PIECES = [
  "\0", "\t", " ", "\r", "\n", "\r\n", "\r\n\r\n", ":", ";", ",", '"', "0", "f", "-", "+", "\x7f",
  "\xe9", "Content-Length: 3\r\n", "Transfer-Encoding: chunked\r\n", "Transfer-Encoding: gzip\r\n",
  "Host: z\r\n", "0\r\n\r\n", "ffffffffffffffff", "x: y\r\n", " chunked", ", chunked",
];
// Whole requests after the damaged one: more than any head or body it left open takes up.
const AFTER =
  "GET /f HTTP/1.1\r\nHost: x\r\n\r\n".repeat(30) +
  "GET /end HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";

// A small deterministic generator (xorshift), so that a run can be repeated.
const MASK = (1n << 64n) - 1n;
let state = BigInt(seed) || 1n;
function below(n) {
  state ^= (state << 13n) & MASK;
  state ^= state >> 7n;
  state ^= (state << 17n) & MASK;
  return Number(state % BigInt(n || 1));
}

/** A request with one or two changes: a bit flipped, a piece put in, a stretch cut or doubled. */
function damaged() {
  let r = REQUESTS[below(REQUESTS.length)];
  for (let changes = 1 + below(2); changes > 0; changes--) {
    const at = below(r.length);
    const to = at + below(12);
    const kind = below(5);
    if (kind === 0) {
      r = r.slice(0, at) + String.fromCharCode(r.charCodeAt(at) ^ (1 << below(8))) + r.slice(at + 1);
    } else if (kind <= 2) {
      r = r.slice(0, at) + PIECES[below(PIECES.length)] + r.slice(at);
    } else if (kind === 3) {
      r = r.slice(0, at) + r.slice(to);
    } else {
      r = r.slice(0, to) + r.slice(at);
    }
  }
  return r;
}

/**
 * The answers on one connection: `200 <what was read>`, or the status alone. With `slowly` the request
 * goes a byte at a time and nothing after it.
 */
function answers(to, request, slowly = false) {
  return new Promise((done) => {
    const c = net.connect(to, "127.0.0.1");
    let all = "";
    // A server that waits for more of a body has read it to the end of `AFTER`.
    const timer = setTimeout(() => c.destroy(), 1000);
    c.on("data", (d) => (all += d.toString("latin1")));
    c.on("error", () => {});
    c.on("close", () => {
      clearTimeout(timer);
      const list = all.split(/HTTP\/1\.1 (?=\d{3} )/).slice(1).filter((a) => !a.startsWith("100"));
      done(list.map((a) => {
        const status = a.slice(0, 3);
        return status === "200" ? `200 ${a.slice(a.indexOf("\r\n\r\n") + 4)}` : status;
      }));
    });
    if (slowly) {
      c.setNoDelay();
      sendSlowly(c, Buffer.from(request, "latin1"));
    } else {
      c.write(Buffer.from(request + AFTER, "latin1"));
    }
  });
}

async function sendSlowly(c, bytes) {
  for (let i = 0; i < bytes.length && !c.destroyed; i++) {
    await new Promise((sent) => c.write(bytes.subarray(i, i + 1), sent));
    // Node's server, in this process, gets a turn for each.
    await new Promise((turn) => setImmediate(turn));
  }
}

/** Whether both took a request and read it differently. */
function apart(velt, node) {
  return velt.some((a, i) => a.startsWith("200") && node[i]?.startsWith("200") && a !== node[i]);
}

/** Differences that are meant (README.md), or null. */
function known(request, velt, node) {
  // Not when both took a request before it: a body read too short leaves the start of a method.
  const unknown = (a) => a.startsWith("200 ") && !http.METHODS.includes(a.split(" ")[1]);
  if (!apart(velt, node) && velt.some(unknown)) return "a method Node doesn't know";
  if (/ HTTP\/1\.0\r\n/.test(request)) return "HTTP/1.0";
  if (/\r\n0+\r\n(?:[^\r]+\r\n)*(?:Transfer-Encoding|Content-Length):/i.test(request)) {
    return "a framing field in the trailers";
  }
  if (/^(?:\r\n)*\S+ http:/i.test(request) && !/^(?:\r\n)*\S+ http:/.test(request)) {
    return "a scheme with capitals";
  }
  return null;
}

/** Whether `velt` and `node`, their answers to `request` and what follows, read it differently. */
async function differ(request, velt, node) {
  if (apart(velt, node)) return true;
  const refused = (list) => list.findIndex((a) => !a.startsWith("200"));
  const v = refused(velt);
  const n = refused(node);
  // Velt refuses the first one: where Node takes it, Velt is the stricter one.
  if (v === 0 || velt.length === 0) return false;
  if (n < 0) return v < 0 && velt.length !== node.length;
  if (v < 0) return true;
  // Both refuse something. Node's 400 for a later request overtakes the answers to those before it,
  // but not when that one comes after them.
  return n === 0 && (await answers(nodePort, request, true))[0] === "400";
}

const node = http.createServer((req, res) => {
  let size = 0;
  req.on("data", (d) => (size += d.length));
  req.on("error", () => {});
  req.on("end", () => {
    const path = req.url.replace(/^http:\/\/[^/?]*/, "").split("?")[0] || "/";
    res.end(`${req.method} ${path} ${size}`);
  });
});
node.on("connect", (_, socket) => socket.end("HTTP/1.1 200 OK\r\n\r\nCONNECT"));
await new Promise((up) => node.listen(0, "127.0.0.1", up));
const nodePort = node.address().port;

let failed = 0;
let same = 0;
let stricter = 0;
const meant = {};
for (let i = 0; i < rounds; i++) {
  const request = damaged();
  const [v, n] = await Promise.all([answers(port, request), answers(nodePort, request)]);
  if (v.join("|") === n.join("|")) {
    same++;
  } else if (!(await differ(request, v, n))) {
    stricter++;
  } else if (known(request, v, n)) {
    meant[known(request, v, n)] = (meant[known(request, v, n)] ?? 0) + 1;
  } else if (++failed <= 20) {
    console.log(`${JSON.stringify(request)}\n  velt: ${v.slice(0, 3).join(" | ")} (${v.length})`);
    console.log(`  node: ${n.slice(0, 3).join(" | ")} (${n.length})`);
  }
}
console.log(`seed ${seed}: ${rounds} requests, ${same} read alike, ${stricter} refused by Velt or`,
  `later by Node, ${failed} read differently; meant:`, meant);
// Neither server took nothing, or everything.
const sound = same > rounds / 4 && same < rounds;
if (!sound) console.log("the servers didn't answer as they should: nothing was compared");
process.exit(failed > 0 || !sound ? 1 : 0);
