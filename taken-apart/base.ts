type Kind = "color" | "theme" | "number" | "other" | "share";
type Value = { readonly kind: Kind; readonly of?: string; readonly at: { from: number; to: number } };
type Field = { readonly name: string; readonly value: Value };
type Tag = { readonly name: string; readonly place: string; readonly fields: Field[]; readonly at: { from: number; to: number } };
type Read = { tags: Tag[]; code: string; themes: string[] };
type Row = { readonly mark: string; readonly from: string; readonly of: string; readonly name: string; readonly kind: Kind; readonly text: string; readonly note: string };
type Refusal = { why: string; again: boolean };
type Step = { says: string; show: (done: boolean) => void; write: (done: boolean) => Refusal };
type Turn = (last: boolean) => boolean;

function read(text: string): Read {
  const tags: Tag[] = [];
  let at = 0;
  for (const line of text.split("\n")) {
    const [name, ...rest] = line.split(" ");
    const fields: Field[] = [];
    for (const r of rest) {
      const [n, v] = r.split("=");
      const kind: Kind = v.startsWith("#") ? "color" : v.startsWith("t.") ? "theme" : "number";
      fields.push({ name: n, value: { kind, at: { from: at, to: at + v.length } } });
    }
    tags.push({ name, place: `A:${tags.length}`, fields, at: { from: at, to: at + line.length } });
    at += line.length + 1;
  }
  return { tags, code: text.toUpperCase(), themes: tags.map((t) => t.name) };
}

class Known {
  text: string;
  tags: Tag[];
  ids: string[];
  code: string;
  themes: string[];
  constructor(text: string) {
    this.text = text;
    const { tags, code, themes } = read(text);
    this.tags = tags;
    this.ids = tags.map((t) => t.place);
    this.code = code;
    this.themes = themes;
  }
  index(id: string): number {
    return this.ids.indexOf(id);
  }
  now(text: string, { tags, code, themes }: Read = read(text)): void {
    [this.text, this.tags, this.code] = [text, tags, code];
    this.themes = themes;
  }
  with(text: string, ids: string[]): void {
    const old = this.ids.values();
    const own = ids.values();
    this.now(text);
    this.ids = this.tags.map((t) => (t.name === "new" ? own.next().value : old.next().value) ?? "");
  }
}

class Sources {
  readonly #files: Map<string, Known> = new Map<string, Known>();
  refused: boolean = false;
  constructor(text: string) {
    this.#files.set("f", new Known(text));
  }
  tag(mark: string): Tag | null {
    const k = this.#files.get("f") ?? null;
    if (k === null) return null;
    const i = k.index(mark);
    return i < 0 ? null : k.tags[i];
  }
  constants(mark: string): string[] {
    return mark === "A:0" ? ["A:1"] : [];
  }
  styleOf(mark: string): string {
    const t = this.tag(mark);
    return t === null ? "" : t.fields.map((f) => `${f.name}=${this.text(mark, f)}`).join(" ");
  }
  text(mark: string, field: Field): string {
    const k = this.#files.get("f")!;
    const line = k.text.split("\n")[k.index(mark)];
    return line.split(" ").find((p) => p.startsWith(`${field.name}=`))?.split("=")[1] ?? "";
  }
  restyle(mark: string, was: string, is: string): string {
    const k = this.#files.get("f")!;
    const lines = k.text.split("\n");
    const i = k.index(mark);
    const now = `${k.tags[i].name} ${was}`;
    if (lines[i] !== now) return `is ${lines[i]}, not ${now}`;
    lines[i] = `${k.tags[i].name} ${is}`;
    k.now(lines.join("\n"));
    return "";
  }
  put(mark: string, text: string): void {
    const k = this.#files.get("f")!;
    k.with(`${text}\n${k.text}`, [mark]);
  }
}

class Themed {
  constructor(readonly role: string) {}
}
class Overs {
  readonly names: string[] = [];
  readonly values: any[] = [];
  put(mark: string, name: string, value: any): void {
    const i = this.names.indexOf(`${mark} ${name}`);
    if (i >= 0) {
      this.values[i] = value;
      return;
    }
    this.names.push(`${mark} ${name}`);
    this.values.push(value);
  }
  shown(): string {
    return this.names.map((n, i) => {
      const v = this.values[i];
      return `${n}:${v instanceof Themed ? (v as Themed).role : v}`;
    }).join(";");
  }
}

function signal<T>(value: T): { value: T } {
  return { value };
}
function kindNow(kind: Kind, text: string): Kind {
  return kind !== "color" && kind !== "theme" ? kind : text.startsWith("t.") ? "theme" : "color";
}

class Tuner {
  readonly #sources: Sources;
  readonly #overs: Overs;
  readonly #turn: { value: number } = signal<number>(0);
  readonly #now: Map<string, string> = new Map<string, string>();
  readonly #stood: Map<string, string> = new Map<string, string>();
  readonly #adds: Map<string, Step> = new Map<string, Step>();
  readonly #outs: Set<string> = new Set<string>();
  readonly #steps: Step[] = [];
  mark: string = "A:0";
  constructor(sources: Sources, overs: Overs) {
    this.#sources = sources;
    this.#overs = overs;
  }
  #take(go: Turn): void {
    for (const last of [false, true]) {
      if (go(last)) break;
    }
    this.#turn.value += 1;
  }
  #do(make: () => Step | null): void {
    let step: Step | null = null;
    this.#take((last) => {
      step ??= make();
      return step === null || this.#go(step, last);
    });
  }
  #tries: number = 0;
  #go(step: Step, last: boolean): boolean {
    this.#tries += 1;
    if (!last && this.#tries % 2 === 1) return false;
    step.show(true);
    const { why } = step.write(true);
    this.#steps.push(step);
    if (why !== "") console.log("refused:", why);
    return true;
  }
  #field(mark: string, name: string): Field | null {
    return this.#sources.tag(mark)?.fields.find((f) => f.name === name) ?? null;
  }
  #written(mark: string, name: string): string {
    const field = this.#field(mark, name);
    return field === null ? "" : this.#sources.text(mark, field);
  }
  text(mark: string, name: string): string {
    return this.#now.get(`${mark} ${name}`) ?? this.#written(mark, name);
  }
  get rows(): Row[] {
    const { mark } = this;
    const all: Row[] = [];
    if (mark === "") return all;
    for (const m of [mark, ...this.#sources.constants(mark)]) {
      const from = m === mark ? "" : `line ${m}`;
      for (const f of this.#sources.tag(m)?.fields ?? []) {
        if (m !== mark && all.some((r) => r.name === f.name)) continue;
        const text = this.text(m, f.name);
        const { of } = f.value;
        const locked = f.name === "locked" && m === mark;
        const kind: Kind = locked ? "other" : kindNow(f.value.kind, text);
        const note = locked ? "locked" : "";
        all.push({ mark: m, from, name: f.name, kind, of: of ?? "", text, note });
      }
    }
    return all;
  }
  add(name: string, first: (t: string) => string): void {
    const { mark } = this;
    const key = `${mark} ${name}`;
    this.#do(() => {
      if (this.#field(mark, name) !== null) return null;
      const step = this.#now.has(key) ? this.#adds.get(key) ?? null : null;
      const made = step ?? this.#adding(mark, name, first("t"));
      this.#adds.set(key, made);
      return made;
    });
  }
  #adding(mark: string, name: string, value: string): Step {
    const key = `${mark} ${name}`;
    let from = this.#sources.styleOf(mark);
    let to = `${from} ${name}=${value}`;
    return {
      says: `${name} ${value} added`,
      show: (done) => {
        if (done) {
          this.#now.set(key, value);
          this.#stood.set(key, value);
          this.#outs.delete(key);
          this.#overs.put(mark, name, value.startsWith("t.") ? new Themed(value.slice(2)) : value);
        } else {
          this.#now.delete(key);
          this.#stood.delete(key);
          this.#outs.add(key);
        }
      },
      write: (done) => {
        const stands = this.#sources.styleOf(mark);
        if (done && stands !== to) {
          [from, to] = [stands, `${stands} ${name}=${value}`];
        }
        const [was, is] = done ? [from, to] : [to, from];
        const why = stands === is ? "" : this.#sources.restyle(mark, was, is);
        return { why, again: false };
      },
    };
  }
  undo(): void {
    const s = this.#steps.pop();
    if (s === undefined) return;
    s.show(false);
    const { why } = s.write(false);
    if (why !== "") console.log("undo refused:", why);
    this.#turn.value += 1;
  }
  get turn(): number {
    return this.#turn.value;
  }
}

function drawn(t: Tuner): string {
  const { rows } = t;
  return rows.map((row, i) => {
    const line = row.kind === "color" || row.kind === "theme" ? `${row.name} hue` : row.name;
    const head = i === 0 || rows[i - 1].from !== row.from ? `[${row.from}]` : "";
    return `${head}${line}=${row.text}(${row.kind})`;
  }).join(" ");
}

const sources = new Sources("Box w=10 h=20\nstyle pad=4 w=3\nText size=12");
const overs = new Overs();
const tuner = new Tuner(sources, overs);
console.log(tuner.turn, drawn(tuner));
tuner.add("tint", (t) => `${t}.accent`);
console.log(tuner.turn, drawn(tuner), "|", overs.shown());
tuner.add("back", () => "#ff0000");
console.log(tuner.turn, drawn(tuner), "|", overs.shown());
tuner.add("gap", () => "7");
console.log(tuner.turn, drawn(tuner), "|", overs.shown());
sources.put("+1", "new a=1");
console.log(tuner.turn, drawn(tuner), sources.styleOf("A:2"), sources.styleOf("+1"));
tuner.add("late", () => "#00ff00");
console.log(tuner.turn, drawn(tuner), "|", overs.shown());
tuner.undo();
console.log(tuner.turn, drawn(tuner));
tuner.mark = "A:2";
tuner.add("tint", (t) => `${t}.text`);
console.log(tuner.turn, drawn(tuner), "|", overs.shown());
for (let k = 0; k < 3; k++) {
  tuner.add(`x${k}`, () => `#00000${k}`);
  console.log(k, tuner.rows.length, tuner.rows.map((r) => r.name).join());
}
