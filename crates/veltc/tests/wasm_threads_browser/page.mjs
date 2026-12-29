// One run of a program (serve.mjs): what it printed, how it ended, and what the page's console said.
const run = await (await fetch("run")).json();
if (run.page === "no-wait") delete Atomics.waitAsync;
let text = "";
let notes = "";
console.warn = (line) => (text += `console: ${line}\n`);
const { runVelt } = await import("./velt_threads.mjs");
const decoders = [new TextDecoder(), new TextDecoder()];
// Of the second stream a line that begins with `note: ` is a figure for a reader, which differs from
// run to run; a line may come in several writes.
let line = "";
const errors = (said) => {
  line += said;
  for (let at; (at = line.indexOf("\n") + 1) > 0; line = line.slice(at)) {
    if (line.startsWith("note: ")) notes += line.slice(0, at);
    else text += line.slice(0, at);
  }
};
// What a program that never ends printed.
const tells = setInterval(() => fetch("so-far", { method: "POST", body: text + notes + line }), 2000);
let end;
try {
  end = `exit ${await runVelt(fetch("program.wasm"), {
    workers: run.workers,
    host: new URL("./host.mjs", import.meta.url),
    data: { asked: run.asked },
    write: (stream, bytes) => {
      const said = decoders[stream - 1].decode(bytes, { stream: true });
      if (stream === 1) text += said;
      else errors(said);
    },
  })}`;
} catch (error) {
  end = `${error}`;
}
clearInterval(tells);
text += line;
const result = { isolated: crossOriginIsolated, text, notes, end };
const more = await (await fetch("result", { method: "POST", body: JSON.stringify(result) })).text();
if (more === "true") location.reload();
