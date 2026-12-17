// Node twin of closure_capture_changed_runs_twice.velt.
function addAndRun(xs, f) {
  xs.push(1);
  const a = f();
  xs.push(2);
  const b = f();
  return a * 10 + b;
}

function fillAndSum(xs, n, f) {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    xs.push(i);
    sum += f();
  }
  return sum;
}

function main() {
  const xs = [];
  console.log(addAndRun(xs, () => xs.length));
  console.log(addAndRun(xs, () => xs[0]));
  const ys = [];
  console.log(fillAndSum(ys, 4, () => ys.length), fillAndSum(ys, 2, () => ys[ys.length - 1]));
  console.log(xs.join(","), ys.join(","));
}

main();
