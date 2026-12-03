const s = new Set();

function keptInside() {
  function h() {
    return 1;
  }
  function wrap(x) {
    s.add(h);
    return x;
  }
  return wrap(5) + h();
}

function keptBeside() {
  function h() {
    return 2;
  }
  function wrap(x) {
    h();
    return x;
  }
  s.add(h);
  return wrap(5) + h();
}

function returned() {
  function h() {
    return 3;
  }
  function wrap(x) {
    h();
    return x;
  }
  wrap(0);
  return h;
}

function main() {
  console.log(keptInside(), keptInside());
  console.log(keptBeside(), keptBeside());
  const f = returned();
  console.log(f(), returned()());
  console.log(s.size > 0);
}

main();
