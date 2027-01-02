// Host functions of worker 0 in a browser, for the programs of tests/wasm_threads and pictures.velt.
// A worker draws when `requestAnimationFrame` calls it, once for each picture of the screen.
export default ({ asked, noWait }) => {
  // This worker's own, before the program's first turn: page.mjs takes the page's.
  if (noWait) delete Atomics.waitAsync;
  let drawn = 0;
  let last = 0;
  let longest = 0;
  const draws = (now) => {
    if (drawn > 0) longest = Math.max(longest, now - last);
    drawn++;
    last = now;
    requestAnimationFrame(draws);
  };
  return {
    page: {
      asked: () => asked,
      later: (n) => new Promise((resolve) => setTimeout(() => resolve(n + 1))),
      /** Settles when the next picture is drawn. */
      picture: () => new Promise((resolve) => requestAnimationFrame(() => resolve(1))),
      draw: () => {
        requestAnimationFrame(draws);
      },
      drawn: () => drawn,
      longest: () => longest,
    },
  };
};
