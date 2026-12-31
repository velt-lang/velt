// The benchmark data of sigx's benchmarks/src/scenarios/data.ts (small-page, the two tables and
// the deep tree), unchanged, so the HTML matches sigx's reference output byte for byte.

/** mulberry32: tiny 32-bit seeded PRNG, returns floats in [0, 1). */
export function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export interface TableRow {
  id: number;
  name: string;
  email: string;
  role: string;
  active: boolean;
  score: number;
}

const FIRST_NAMES = ["Ada", "Grace", "Tim & Tam", "Alan <The Great>", "Edsger", "\"Deno\"", "Barbara", "Linus"];
const LAST_NAMES = ["Lovelace", "Hopper & Co", "O\"Connor", "Turing", "Dijkstra", "Liskov <jr>", "Kernighan", "Ritchie"];
const ROLES = ["admin", "editor", "viewer", "owner"];

export function tableRows(n: number): TableRow[] {
  const rng = mulberry32(0xc0ffee);
  const rows: TableRow[] = [];
  for (let i = 0; i < n; i++) {
    const first = FIRST_NAMES[Math.floor(rng() * FIRST_NAMES.length)];
    const last = LAST_NAMES[Math.floor(rng() * LAST_NAMES.length)];
    rows.push({
      id: i + 1,
      name: `${first} ${last}`,
      email: `user+${i + 1}&tag@example.com`,
      role: ROLES[i % ROLES.length],
      active: rng() < 0.5,
      score: Math.round(rng() * 10000) / 100,
    });
  }
  return rows;
}

export function scoreColor(score: number): string {
  return score >= 50 ? "#0a7f2e" : "#b00020";
}

export interface NavLink {
  href: string;
  label: string;
}

export interface CardData {
  title: string;
  paragraphs: string[];
}

export interface SmallPageData {
  title: string;
  navLinks: NavLink[];
  cards: CardData[];
  footer: string;
}

export function smallPageData(): SmallPageData {
  return {
    title: "SSR Benchmark — Small Page",
    navLinks: [
      { href: "/", label: "Home" },
      { href: "/docs", label: "Docs & Guides" },
      { href: "/blog", label: "Blog" },
      { href: "/about", label: "About <us>" },
      { href: "/contact", label: "Contact" },
    ],
    cards: [
      { title: "Fast & lean", paragraphs: ["Renders straight to a string.", "No client runtime needed for this page."] },
      { title: "Streaming \"TTFB\"", paragraphs: ["First byte before the last row.", "Backpressure-aware output."] },
      { title: "Escaping <safely>", paragraphs: ["All text is HTML-escaped.", "Attributes too — it's table stakes."] },
    ],
    footer: "© 2026 bench & co — all comparisons rendered server-side",
  };
}

/** The books of the app's list page. */
export interface Book {
  id: number;
  title: string;
  author: string;
  year: number;
  likes: number;
}

export function bookRows(n: number, seed: number): Book[] {
  return tableRows(n).map((r) => ({
    id: r.id + seed,
    title: `The book of ${r.name}`,
    author: r.name,
    year: 1900 + (r.id % 100),
    likes: r.id % 7,
  }));
}
