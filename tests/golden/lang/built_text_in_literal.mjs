// A text built by a call, given in an object with a literal union beside it, in a branch: `last`
// is a copy of it, right in every round.
                   
                  
                       
 

let last = "";

function plain(i) {
  return { error: `player ${i} is too far away`, n: i };
}

function take(m) {
  last = m.message.slice(0);
  if (m.code !== "signal") {
    console.log("code", m.code);
  }
}

let wrong = 0;
for (let i = 0; i < 300; i++) {
  const r = plain(i);
  if (i >= 0) {
    take({ message: r.error, code: "signal" });
  }
  if (last !== `player ${i} is too far away` || r.n !== i) {
    wrong++;
  }
}
console.log(last, wrong);
