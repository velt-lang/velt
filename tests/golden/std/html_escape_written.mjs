// Node twin of html_escape_written.velt: escapeHtml as velt/text escapes (`'` as `&#39;`), and
// velt/jsx's text as react-dom's renderToString writes it (`'` as `&#x27;`).

function escapeHtml(s) {
  return s.replace(/[&<>"']/g, (c) =>
    c === "&" ? "&amp;" : c === "<" ? "&lt;" : c === ">" ? "&gt;" : c === '"' ? "&quot;" : "&#39;",
  );
}

function reference(s) {
  let out = "";
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c == "&") {
      out += "&amp;";
    } else if (c == "<") {
      out += "&lt;";
    } else if (c == ">") {
      out += "&gt;";
    } else if (c == "\"") {
      out += "&quot;";
    } else if (c == "'") {
      out += "&#39;";
    } else {
      out += c;
    }
  }
  return out;
}

function lone(s) {
  let count = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      const d = s.charCodeAt(i + 1);
      if (d >= 0xdc00 && d <= 0xdfff) {
        i++;
        continue;
      }
    }
    if (c >= 0xd800 && c <= 0xdfff) {
      count++;
    }
  }
  return count;
}

function unitSum(s) {
  let sum = 0;
  for (let i = 0; i < s.length; i++) {
    sum = (sum * 31 + s.charCodeAt(i) + i) % 1000000007;
  }
  return sum;
}

// A low surrogate: appended, it pairs with a lone high surrogate the text ends with.
const LOW = String.fromCharCode(0xdc00);

let failures = 0;
let cases = 0;

function check(s) {
  cases++;
  const e = escapeHtml(s);
  const r = reference(s);
  const tail = e.length > 3 ? e.slice(3) : e;
  if (
    e !== r ||
    e.length != r.length ||
    unitSum(e) != unitSum(r) ||
    lone(e) != lone(r) ||
    e.toUpperCase() !== r.toUpperCase() ||
    JSON.stringify(e) !== JSON.stringify(r) ||
    e + LOW !== r + LOW ||
    (e + LOW).codePointAt(e.length - 1) != (r + LOW).codePointAt(r.length - 1) ||
    JSON.stringify(e + LOW) !== JSON.stringify(r + LOW) ||
    tail !== r.slice(r.length > 3 ? 3 : 0) ||
    (e + "|").length != r.length + 1 ||
    e.indexOf("&") != r.indexOf("&")
  ) {
    failures++;
    if (failures <= 5) {
      console.log("differs:", JSON.stringify(s), JSON.stringify(e), JSON.stringify(r));
    }
  }
  // velt/jsx's text (react-dom's escaping, `'` as `&#x27;`).
  const j = "<p>" + escapeHtml(s).replaceAll("&#39;", "&#x27;") + "</p>";
  const jr = "<p>" + reference(s).replaceAll("&#39;", "&#x27;") + "</p>";
  if (j !== jr || j.length != jr.length || unitSum(j) != unitSum(jr) || j + LOW !== jr + LOW) {
    failures++;
    if (failures <= 5) {
      console.log("jsx differs:", JSON.stringify(s), JSON.stringify(j), JSON.stringify(jr));
    }
  }
}

const specials = ["&", "<", ">", "\"", "'"];
const fillers = ["a", "é", "フ", "😀", String.fromCharCode(0xd800), String.fromCharCode(0xdc00)];

for (const f of fillers) {
  for (let n = 1; n <= 40; n++) {
    for (let at = 0; at < n; at += 1) {
      for (const sp of specials) {
        let s = "";
        for (let k = 0; k < n; k++) {
          s += k == at ? sp : f;
        }
        check(s);
      }
    }
  }
}
for (let n = 1; n <= 70; n++) {
  let run = "";
  for (let k = 0; k < n; k++) {
    run += specials[k % 5];
  }
  check(run);
  check("x" + run + "y");
  check("é" + run + String.fromCharCode(0xd83d));
  check(run + String.fromCharCode(0xde00) + run);
}
const plain = "plain text, no entities: é フ 😀 " + String.fromCharCode(0xd800);
console.log(escapeHtml(plain) === plain, escapeHtml("").length);
console.log(escapeHtml("<b>\"Tom\" & 'Jerry'</b>"));
const wide = "€ < 😀 > " + String.fromCharCode(0xd800) + " & é";
console.log(JSON.stringify(escapeHtml(wide)), escapeHtml(wide).length);
console.log(escapeHtml("0123456789abcdef&0123456789abcdef<").length);
console.log(cases, "cases,", failures, "differ");
