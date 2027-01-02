import net from "node:net";
const send = (data, end) => new Promise((res) => { const c = net.connect(18601, "127.0.0.1", () => { c.write(data); if (end) c.end(); }); let b = ""; c.on("data", (d) => b += d); c.on("error", () => {}); c.on("close", () => res(b)); setTimeout(() => c.destroy(), 3000); });
console.log("pipelined after close:", JSON.stringify(await send("GET /a HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\nGET /b HTTP/1.1\r\nHost: x\r\n\r\n", true)));
console.log("absolute form:", JSON.stringify(await send("GET http://other/users/5 HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n", false)));
console.log("bad chunk:", JSON.stringify(await send("POST /c HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\nzz\r\n", false)));
