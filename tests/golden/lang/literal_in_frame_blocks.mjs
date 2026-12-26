// See the .velt.
class Light {
  look = { intensity: 1 };
  sets = 0;
  set(p) {
    if (p.intensity !== undefined) {
      this.look.intensity = p.intensity;
      this.sets++;
    }
    if (p.color) {
      this.look.color = p.color;
    }
  }
}

class Size {
  constructor(p) {
    this.area = (p.intensity ?? 1) * (p.at ?? 1);
  }
}

const seen = { intensity: 2, more: 1 };
const view = seen;
view.intensity = 3;
const held = { at: 1 };

function left(p) {
  return p ? p.at ?? 0 : -1;
}

function taken({ intensity, at }) {
  return (intensity ?? 0) + (at ?? 0);
}

function through(p, n) {
  return n > 0 ? through(p, n - 1) : taken(p) + left(p);
}

function changed(p) {
  p.at = (p.at ?? 0) + 1;
  return p.at;
}

async function waits(n) {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    sum += taken({ intensity: i, at: 1 });
  }
  await new Promise((ok) => setTimeout(ok, 0));
  return sum;
}

const l = new Light();
let sum = 0;
let last = null;
const maybe = process.argv.length > 0 ? l : null;
const each = (i) => maybe?.set({ intensity: i, color: "red" });
for (let i = 0; i < 1000; i++) {
  l.set({ intensity: i });
  each(i);
  sum += left({ at: i }) + taken({ at: i }) + through({ intensity: i }, 3) + changed({ at: i });
  if (i % 100 === 0) {
    last = new Size({ intensity: i, at: 2 });
  }
}
console.log(l.sets, l.look.intensity, l.look.color, sum, last?.area);
console.log(await waits(1000), seen.intensity, held.at);
