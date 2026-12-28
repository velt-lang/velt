// Host functions of worker 0, made of the `data` the page passed.
export default ({ more }) => ({
  page: {
    later: (n) => new Promise((resolve) => setImmediate(() => resolve(n + more))),
    asked: () => Number(process.env.ASKED ?? 0),
  },
});
