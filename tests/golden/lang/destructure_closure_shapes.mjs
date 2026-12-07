
function shapes() {
  const [f, n] = [() => n + 1, 41];
  const [a,, b] = [() => "a" + b(), 0, () => "b"];
  const [c, d = () => c() * 2] = [() => 3];
  const [e, g = 5] = [() => g + 1, undefined];
  const [h, ...more] = [() => more.length, 1, 2, 3];
  const [p, [q, r]] = [() => q() + r(), [() => "q", () => "r"]];
  return [f(), a(), d(), e(), h(), p()].join(" ");
}

function main() {
  console.log(shapes());
}

main();
