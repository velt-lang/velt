import net from "node:net";
net.createServer((s) => { s.on("error", () => {}); let buf = ""; s.on("data", (d) => { if (buf === null) return; buf += d.toString("latin1"); if (!buf.includes("\r\n\r\n")) return;
  console.error(buf.split("\r\n")[0]);
  if (buf.startsWith("PUT")) { const b = "the upload is larger than 10485760 bytes"; s.write(`HTTP/1.1 413 Payload Too Large\r\nContent-Type: text/plain\r\nContent-Length: ${b.length}\r\nConnection: close\r\n\r\n${b}`); buf = null; s.end(); setTimeout(() => s.destroy(), 20); }
  else { s.end("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"); buf = null; } }); }).listen(18555, "127.0.0.1");
