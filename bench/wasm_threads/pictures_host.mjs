// The host function of pictures.velt: the time a picture of worker 0's own event loop comes.
export default () => ({
  page: {
    frame: () => new Promise((resolve) => requestAnimationFrame(() => resolve(performance.now()))),
  },
});
