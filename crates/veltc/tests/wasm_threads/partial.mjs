// Both streams go to the same place so the order is checked too.
import { readFileSync, writeSync } from "node:fs";
import { runVelt } from "./velt_web.mjs";

const module = new WebAssembly.Module(readFileSync(process.argv[2]));
const flush = WebAssembly.Module.exports(module).some((e) => e.name === "velt_flush");
if (flush !== (process.env.PRINTS === "yes")) throw new Error("unexpected exports");
const imports = {
  page: {
    stop() {
      throw new WebAssembly.RuntimeError("ended");
    },
  },
};
let text = "";
process.exitCode = await runVelt(module, {
  imports,
  write: (_, bytes) => {
    text += new TextDecoder().decode(bytes);
    writeSync(1, bytes);
  },
});

// With no write callback the browser's console collects whole lines. It must
// show the last unfinished one too, ahead of the trap.
const lines = [];
console.log = console.error = (line) => lines.push(line);
const code = await runVelt(module, { imports });
if (code !== process.exitCode || lines.join("") !== text.trimEnd()) {
  throw new Error(JSON.stringify({ code, lines, text }));
}
