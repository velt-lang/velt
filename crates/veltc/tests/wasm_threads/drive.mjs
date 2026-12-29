// Runs a module of several threads with the host functions of host.mjs, as a page does.
import { readFileSync } from "node:fs";
import { runVelt } from "./velt_threads.mjs";

process.exitCode = await runVelt(readFileSync(process.argv[2]), {
  workers: Number(process.env.VELT_THREADS),
  host: new URL("./host.mjs", import.meta.url),
  data: { more: 1 },
  env: { VELT_RC_STATS: process.env.VELT_RC_STATS ?? "" },
  write: (stream, bytes) =>
    (stream === 1 || process.env.ONE_STREAM ? process.stdout : process.stderr).write(bytes),
});
