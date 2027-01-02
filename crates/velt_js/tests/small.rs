//! A module written small (`How::small`), as it is shipped: comments go, and white space stays
//! only where two tokens need it or a line's end may end a statement. A text, a template, a
//! regular expression and JSX text keep every character, and the map says where each token comes
//! from.

use velt_common::FileId;
use velt_js::{written, How, Tsx, Written};
use velt_syntax::{parse_with, token_ranges_as, ParseOptions};

fn write(source: &str, small: bool) -> Written {
    let options = ParseOptions {
        tsx: true,
        for_js: true,
        ..Default::default()
    };
    let parsed = parse_with(FileId(0), source, &options);
    let errors: Vec<_> = parsed.diags.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{source}\n{errors:?}");
    let tokens = token_ranges_as(source, &options);
    let how = How {
        tsx: Tsx::Calls("ui/jsx-runtime"),
        specifier: &|s| s.to_string(),
        small: small.then_some(&tokens),
    };
    written(&parsed.module, source, &how).expect("JavaScript")
}

fn small(source: &str) -> String {
    write(source, true).text
}

#[test]
fn comments_and_the_white_space_of_types_go() {
    let source = "// A counter.
export function count(from: number, to: number): number {
  /* both ends */
  let n: number = 0;
  for (let i = from; i <= to; i++) {
    n += i; // add
  }
  return n;
}
";
    assert_eq!(
        small(source),
        "export function count(from,to){let n=0;for(let i=from;i<=to;i++){n+=i;}\nreturn n;}"
    );
}

#[test]
fn a_first_line_for_the_shell_stays_a_line() {
    let source =
        "#!/usr/bin/env node\r\n// The answer.\r\nconst a: number = 42\r\nconsole.log(a)\r\n";
    assert_eq!(
        small(source),
        "#!/usr/bin/env node\r\nconst a=42\nconsole.log(a)"
    );
}

#[test]
fn a_type_of_several_lines_leaves_nothing() {
    let source = "type Row = {
  id: number;
  title: string;
};
interface Named { name: string }
export const rows: Row[] = [];
export const names: Named[] = [];
";
    assert_eq!(small(source), "export const rows=[];export const names=[];");
}

#[test]
fn texts_keep_every_character() {
    for text in [
        r#""a  b // c /* d */ e""#,
        r#"'it\'s  here'.length"#,
        r#"'\'  //  \\'"#,
        "`a  b\n  // c\n  /* d */`",
        "`${ 1 +  2 }  between  ${ `in  ner ${ 3 }` }  end`",
        r#"/a  b\/\/ c[/ ]  /g"#,
        r#"/[/*]  +/.test("x  y")"#,
        r#""\u{2028}  \n""#,
    ] {
        let source = format!("export const v = {text}; // after\n");
        let out = small(&source);
        let kept = match text.starts_with("`${") {
            // The values of a template are code: only its texts stay as they are.
            true => "`${1+2}  between  ${`in  ner ${3}`}  end`".to_string(),
            false => text.to_string(),
        };
        assert_eq!(out, format!("export const v={kept};"), "{source}");
    }
}

#[test]
fn jsx_text_and_attribute_texts_keep_every_character() {
    let source = "export const a = (
  <p title=\"two  spaces // here\">
    it's  /* not */ a  comment {1 +  2} // nor this
  </p>
);
";
    let out = small(source);
    assert!(out.contains("\"two  spaces // here\""), "{out}");
    assert!(
        out.contains("it's  /* not */ a  comment") && out.contains("// nor this"),
        "{out}"
    );
    assert!(out.contains("1+2"), "{out}");
    assert_eq!(out, write(source, true).text);
    // The same texts as in the form that keeps its lines.
    let texts = |t: &str| -> Vec<String> {
        let parts = t.split('"').skip(1).step_by(2);
        parts.map(str::to_string).collect()
    };
    assert_eq!(texts(&out), texts(&write(source, false).text));
}

#[test]
fn what_two_tokens_need_between_them_stays() {
    for (source, want) in [
        (
            "let a = 1; export const b = a + +a;",
            "let a=1;export const b=a+ +a;",
        ),
        (
            "let a = 1; export const b = a - -a;",
            "let a=1;export const b=a- -a;",
        ),
        (
            "let a = 1; export const b = a++ + a;",
            "let a=1;export const b=a++ +a;",
        ),
        (
            "export const b = typeof  null;",
            "export const b=typeof null;",
        ),
        (
            "export const b = 1 .toFixed(2);",
            "export const b=1 .toFixed(2);",
        ),
        (
            "export const b = 4 / 2 / /x/.source.length;",
            "export const b=4/2/ /x/.source.length;",
        ),
        (
            "export const b = 1 in  [0, 1];",
            "export const b=1 in[0,1];",
        ),
        (
            "export const b = (x: number) => x < - 1;",
            "export const b=(x)=>x<-1;",
        ),
        (
            "export const b = true ? .5 : 1;",
            "export const b=true? .5:1;",
        ),
        (
            "export const b = async  () => { await  0; };",
            "export const b=async()=>{await 0;};",
        ),
        (
            "class A { static  #n = 1; static get n() { return A.#n; } }",
            "class A{static #n=1;static get n(){return A.#n;}}",
        ),
    ] {
        assert_eq!(small(source), want, "{source}");
    }
}

#[test]
fn a_line_end_that_may_end_a_statement_stays() {
    for (source, want) in [
        (
            "let a = 1\nlet b = 2\nexport const c = a\n  + b\n",
            "let a=1\nlet b=2\nexport const c=a\n+b",
        ),
        (
            "const f = () => 1\n;[1].forEach(f)\n",
            "const f=()=>1\n;[1].forEach(f)",
        ),
        ("let a = 1\n// note\n;(a)\n", "let a=1\n;(a)"),
        ("let a = 1 /* one\n two */ let b = 2\n", "let a=1\nlet b=2"),
        (
            "function f() {\n  return\n  1\n}\n",
            "function f(){return\n1}",
        ),
        ("let i = 0, j = 0\ni\n++\nj\n", "let i=0,j=0\ni\n++\nj"),
        (
            "export const p = Promise\n  .resolve(1)\n  .then((v) => v)\n",
            "export const p=Promise.resolve(1).then((v)=>v)",
        ),
        (
            "export const l = [\n  1,\n  2,\n]\n",
            "export const l=[1,2,]",
        ),
        (
            "let x = 1\nlet y = x as\n  number\n;(y)\n",
            "let x=1\nlet y=x\n;(y)",
        ),
    ] {
        assert_eq!(small(source), want, "{source}");
    }
}

/// Every place of the map names the same characters in the source, and every token of the source
/// that is copied has a place.
#[test]
fn the_map_says_where_each_token_comes_from() {
    let source = "// Rows of a table.
import { find } from \"./find\";

export interface Row { id: number; title: string }

export enum Kind { Plain, Bold = \"b\" }

/** One row as text. */
export function line(row: Row, kind: Kind = Kind.Plain): string {
  const mark: string = kind === Kind.Bold ? \"**\" : \"\";
  return `${ mark }${ row.id }:  ${ row.title }${ mark }`; // two blanks stay
}

export const first = (rows: Row[]): Row | undefined => find(rows, (r: Row) => /^a  b/.test(r.title));
";
    let out = write(source, true);
    assert!(out.text.len() * 2 < source.len() * 2 - 200, "{}", out.text);
    let places = &out.map.places;
    assert!(places.windows(2).all(|w| w[0].0 < w[1].0), "{places:?}");
    for (i, &(to, from)) in places.iter().enumerate() {
        let end = places.get(i + 1).map_or(out.text.len() as u32, |p| p.0);
        let here = &out.text[to as usize..end as usize];
        // What is copied stands in the source as it does here, up to what a gap needed.
        let copied = here.trim_end_matches([' ', '\n']);
        let there = &source[from as usize..];
        if there.starts_with(copied) {
            continue;
        }
        // What is written anew (an enum, a specifier) stands for something at its place.
        assert!((from as usize) < source.len(), "{here:?} from {from}");
    }
    for word in ["line", "mark", "row", "first", "find", "rows", "title"] {
        for (at, _) in out.text.match_indices(word) {
            let from = out.map.source_of(at as u32).expect("a place") as usize;
            assert!(
                source[from..].starts_with(word),
                "{word} at {at} from {from}"
            );
        }
    }
    let json = out.map.to_json("rows.ts", source, &out.text);
    let map: serde_json::Value = serde_json::from_str(&json).expect("JSON");
    let lines = out.text.matches('\n').count();
    let mapped = map["mappings"].as_str().expect("mappings");
    assert_eq!(mapped.matches(';').count(), lines, "{mapped}");
}

#[test]
fn what_is_written_anew_is_small_too() {
    let source = "enum Kind { Plain, Bold = \"b  b\" }
export const a = <p title=\"t  t\" on={ () => Kind.Plain }>x  y</p>;
";
    assert_eq!(
        small(source),
        "import{jsx as _jsx}from\"ui/jsx-runtime\";var Kind={};Kind[Kind[\"Plain\"]=0]=\"Plain\";Kind[\"Bold\"]=\"b  b\";\
         export const a=_jsx(\"p\",{\"title\":\"t  t\",\"on\":()=>Kind.Plain,children:\"x  y\"});"
    );
}
