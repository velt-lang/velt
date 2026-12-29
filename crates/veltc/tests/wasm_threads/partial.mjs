// Both streams go to the same place so the order is checked too.
import { readFileSync, writeSync } from "node:fs";
import { runVelt } from "./velt_web.mjs";

const module = new WebAssembly.Module(readFileSync(process.argv[2]));
const flush = WebAssembly.Module.exports(module).some((e) => e.name === "velt_flush");
if (flush !== (process.env.PRINTS === "yes")) throw new Error("unexpected exports");
process.exitCode = await runVelt(module, {
  imports: {
    page: {
      stop() {
        throw new WebAssembly.RuntimeError("ended");
      },
    },
  },
  write: (_, bytes) => writeSync(1, bytes),
});
