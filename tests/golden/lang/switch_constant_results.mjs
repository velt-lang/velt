// Switches whose arms only give constants: the same results for every case, between the cases and
// outside them, whatever the type switched on or given.

function letter(c) {
  switch (c) {
    case 65:
    case 97:
      return 0;
    case 67:
    case 99:
      return 1;
    case 71:
    case 103:
      return 2;
    default:
      return 3;
  }
}

function weight(c) {
  switch (c) {
    case -3:
      return 0.5;
    case -1:
      return -2.25;
    case 0:
      return 1e300;
    case 2:
      return 0.1;
    case 3:
      return 7;
    default:
      return -0.75;
  }
}

// No value between the cases goes to the default, which does more than give a constant.
function noted(c, seen) {
  let r = 0;
  switch (c) {
    case 10:
      r = 4;
      break;
    case 11:
      r = -4;
      break;
    case 12:
      r = 1000000;
      break;
    case 13:
      r = 4;
      break;
    default:
      seen.push(c);
      r = 9;
  }
  return r;
}

// Values far apart.
function sparse(c) {
  switch (c) {
    case -2147483648:
      return 1;
    case -5:
      return 20;
    case 70000:
      return 3;
    case 2147483647:
      return 44;
    default:
      return 5;
  }
}

// One arm is not a constant.
function mixed(c) {
  switch (c) {
    case 1:
      return 8;
    case 2:
      return 3;
    case 3:
      return c * 100;
    case 4:
      return 5;
    default:
      return 0;
  }
}

function main() {
  const inputs = [
    -2147483648, -2147483647, -100, -5, -4, -3, -2, -1, 0, 1, 2, 3, 4, 9, 10, 11, 12, 13, 14, 64,
    65, 66, 67, 68, 70, 71, 72, 96, 97, 98, 99, 100, 102, 103, 104, 255, 70000, 2147483647,
  ];
  const seen = [];
  for (const c of inputs) {
    console.log(c, letter(c), weight(c), noted(c, seen), sparse(c), mixed(c));
  }
  console.log(seen.length, seen.join(" "));
}
main();
