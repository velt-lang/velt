// One run of a program (serve.mjs): what it printed, how it ended, and what the page's console said.
const run = await (await fetch("run")).json();
document.querySelector("#said").textContent = sessionStorage.getItem("said") ?? "the first run";
if (run.page === "no-wait") delete Atomics.waitAsync;
let text = "";
let notes = "";
const toConsole = run.module.endsWith("worker_tail.wasm");
if (toConsole) console.log = (line) => (text += line + "\n");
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
    marks: (marks, heard) => {
      notes += `note: ${run.module.split("/").slice(-2).join("/")} asked ${run.asked}\n`;
      for (let i = 0; i < marks.length; i += 64) {
        if (marks[i]) notes += `note:   worker ${i / 64}: ${[...marks.slice(i + 1, i + 1 + marks[i])].join(" ")}\n`;
      }
      for (const line of heard) notes += `note:   the page heard ${line}\n`;
    },
    host: new URL("./host.mjs", import.meta.url),
    data: { asked: run.asked, noWait: run.page === "no-wait" },
    write: toConsole ? undefined : (stream, bytes) => {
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
// A stack that is out: the program's own check stops it, or the engine's limit on nested calls, whose
// place each engine chooses. One end for both.
// (Firefox's `InternalError` is a plain `Error` once it comes from another thread.)
const TRAP = "wasm trap: the stack ran out: calls too deep, or locals too large\n";
if ((end === "exit 134" && text.endsWith(TRAP)) || /^(RangeError: Maximum call stack size exceeded|(Internal)?Error: too much recursion)/.test(end)) {
  end = "the stack ran out";
  if (text.endsWith(TRAP)) text = text.slice(0, -TRAP.length);
}
const result = { isolated: crossOriginIsolated, text, notes, end };
const answer = await fetch("result", { method: "POST", body: JSON.stringify(result) });
const { more, text: said } = await answer.json();
sessionStorage.setItem("said", said);
document.querySelector("#said").textContent = said;
if (more) location.reload();
