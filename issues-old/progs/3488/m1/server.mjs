import https from "node:https"; import fs from "node:fs";
const [k, c, port] = process.argv.slice(2);
https.createServer({ key: fs.readFileSync(k), cert: fs.readFileSync(c) }, (q, r) => setTimeout(() => r.end("ok"), 20)).listen(+port, "127.0.0.1");
