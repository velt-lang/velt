function run() {
  const [f, g] = [
    (x) => (x <= 0 ? 0 : g(x - 1) + 1),
    (n) => (n <= 0 ? 0 : f(n - 1) + 1),
  ];
  return f(5);
}

function kinds() {
  const [num, str] = [() => 1, () => "s"];
  return typeof num() + " " + typeof str();
}

function three() {
  let [a, b, c] = [
    function (k) {
      return k > 0 ? b(k - 1) : "a";
    },
    (k) => (k > 0 ? c(k - 1) : "b"),
    (k) => (k > 0 ? a(k - 1) : "c"),
  ];
  const r = a(4);
  a = (k) => "replaced " + k;
  return r + " " + c(1);
}

const [even, odd] = [
  (n) => (n == 0 ? true : odd(n - 1)),
  (n) => (n == 0 ? false : even(n - 1)),
];

let [twice, base] = [() => base() * 2, () => 2];

function rebase() {
  base = () => 50;
}

function main() {
  console.log(run());
  console.log(kinds());
  console.log(three());
  console.log(even(10), odd(7));
  console.log(twice());
  rebase();
  console.log(twice(), base());
  base = () => 7;
  console.log(twice());
}

main();
