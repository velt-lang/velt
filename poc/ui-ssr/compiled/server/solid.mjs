// solid.mjs <solid|solid-tuned> html | time <n>: Solid's server rendering on Node
const [how, mode, n] = process.argv.slice(2);
const { html } = await import(`../../out/compiled/${how}.server.mjs`);
const { makeBooks } = await import("../../out/compiled/data.mjs");
const books = makeBooks(1000);
if (mode === "html") process.stdout.write(html(books));
else {
  for (let i = 0; i < n; i++) html(books);
  const times = [];
  for (let i = 0; i < n; i++) {
    const t = performance.now();
    html(books);
    times.push(performance.now() - t);
  }
  times.sort((a, b) => a - b);
  console.log(`${how} ${times[n >> 1].toFixed(3)} ${times[0].toFixed(3)}`);
}
