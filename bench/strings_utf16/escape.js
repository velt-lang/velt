// HTML escaping (same workload as escape.velt): a server renderer's escape of text nodes and
// attribute values (& < > " '), sigx's `escapeHtml`, over text nodes of 16 to 80 characters cut
// from three texts like char_code_at's (Latin with ~5% accented letters, CJK, and emoji-heavy),
// with one character in 30 one to escape. 20 rounds over each text's nodes.
class Rng {
  seed = 42;

  next(n) {
    this.seed = (this.seed * 48271) % 2147483647;
    return this.seed % n;
  }

  pick(xs) {
    return xs[this.next(xs.length)];
  }
}

const ASCII = "abcdefghijklmnopqrstuvwxyz";
const ACCENTS = "é è à ü ö ç ñ å ø ß";
const CJK = "的 一 是 不 了 人 我 在 有 他 这 中 大 来 上 国 个 到 说 们 为 子 和 你 地 出 道 也 时 年 得 就";
const EMOJI = "😀 🎉 🚀 🌍 🔥 💡 🐍 🍕 ❤️ 👍🏽";
const SPECIAL = "& < > \" '";

/** `chars` characters, one in 30 to escape, the others from `pick`. */
function text(rng, chars, pick) {
  const special = SPECIAL.split(" ");
  const parts = [];
  for (let i = 0; i < chars; i++) {
    parts.push(rng.next(30) == 0 ? rng.pick(special) : pick(rng));
  }
  return parts.join("");
}

const ascii = ASCII.split("");
const accents = ACCENTS.split(" ");
const cjkChars = CJK.split(" ");
const emojiChars = EMOJI.split(" ");

function latin(rng) {
  if (rng.next(8) == 0) {
    return " ";
  }
  return rng.next(20) == 0 ? rng.pick(accents) : rng.pick(ascii);
}

function cjk(rng) {
  return rng.next(16) == 0 ? "。" : rng.pick(cjkChars);
}

function emoji(rng) {
  return rng.next(3) == 0 ? rng.pick(emojiChars) : rng.pick(ascii);
}

/** sigx's escaping of text and attribute values: & < > " ' */
function escapeHtml(s) {
  let i = 0;
  const n = s.length;
  for (; i < n; i++) {
    const c = s.charCodeAt(i);
    if (c == 38 || c == 60 || c == 62 || c == 34 || c == 39) break;
  }
  if (i == n) return s;
  let out = s.substring(0, i);
  let last = i;
  for (; i < n; i++) {
    const c = s.charCodeAt(i);
    let rep = "";
    if (c == 38) rep = "&amp;";
    else if (c == 60) rep = "&lt;";
    else if (c == 62) rep = "&gt;";
    else if (c == 34) rep = "&quot;";
    else if (c == 39) rep = "&#39;";
    else continue;
    if (last < i) out += s.substring(last, i);
    out += rep;
    last = i + 1;
  }
  if (last < n) out += s.substring(last, n);
  return out;
}

/** The text cut into nodes of 16 to 80 characters (code units), each escaped 20 times. */
function run(name, rng, s) {
  const nodes = [];
  let at = 0;
  while (at < s.length) {
    const len = 16 + rng.next(65);
    nodes.push(s.slice(at, at + len));
    at += len;
  }
  let total = 0;
  let h = 0;
  for (let round = 0; round < 20; round++) {
    for (const node of nodes) {
      const e = escapeHtml(node);
      total += e.length;
      h = (h * 31 + e.length) % 1000000007;
    }
  }
  const sample = escapeHtml(nodes[7]);
  console.log(`${name} nodes=${nodes.length} total=${total} hash=${h} sample=${sample.length}`);
}

const rng = new Rng();
const latinText = text(rng, 50000, latin);
run("latin", rng, latinText);
const cjkText = text(rng, 50000, cjk);
run("cjk", rng, cjkText);
const emojiText = text(rng, 50000, emoji);
run("emoji", rng, emojiText);
