// One run of a program (serve.mjs): what it printed, how it ended, and what the page's console said.
const run = await (await fetch("run")).json();
if (run.page === "no-wait") delete Atomics.waitAsync;
let text = "";
let notes = "";
console.warn = (line) => (text += `console: ${line}\n`);
const { runVelt } = await import("./velt_threads.mjs");
const decoders = [new TextDecoder(), new TextDecoder()];
let end;
try {
  end = `exit ${await runVelt(fetch("program.wasm"), {
    workers: run.workers,
    host: new URL("./host.mjs", import.meta.url),
    data: { asked: run.asked },
    write: (stream, bytes) => {
      const said = decoders[stream - 1].decode(bytes, { stream: true });
      // A figure for a reader, which differs from run to run.
      if (said.startsWith("note: ")) notes += said;
      else text += said;
    },
  })}`;
} catch (error) {
  end = `${error}`;
}
const result = { isolated: crossOriginIsolated, text, notes, end };
const more = await (await fetch("result", { method: "POST", body: JSON.stringify(result) })).text();
if (more === "true") location.reload();
