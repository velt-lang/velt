
function k() {
  throw null;
}

function u() {
  throw undefined;
}

const g = () => {
  throw null;
};

function main() {
  try {
    k();
  } catch (e) {
    console.log(e === null, e == undefined, typeof e);
  }
  try {
    u();
  } catch (e) {
    console.log(e === undefined, e === null, typeof e);
  }
  try {
    g();
  } catch (e) {
    console.log(e === null, String(e));
  }
}

main();
