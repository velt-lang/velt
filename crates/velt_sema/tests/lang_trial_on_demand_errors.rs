//! A trial (a check that is undone, `FnCx::trial_with`) that checks another function's body on
//! demand: that body's errors are its own, reported once by its own check, and they don't fail
//! the trial (#4945). The trial of a closure stored into a generic function type finds what the
//! closure rejects with; it checked `withScope` (through what the async call throws), whose
//! error failed the trial, and the program got a second, wrong error at the closure (`expected
//! Promise<string>, found Promise<string, UrlError>`, sigx's `fetch-handler.ts:119`).

mod common;

use common::programs::{err_src, ok_src};

const HANDLER: &str = r#"
export type Handler<P = unknown> = (
  request: string,
  ...rest: undefined extends P ? [p?: P] : [p: P]
) => Promise<string>;

export function makeHandler<P = unknown>(prefix: string): Handler<P> {
  return (request, ...rest) =>
    withScope(async function handle(): Promise<string> {
      const parsed = new URL(request);
      const p = rest[0] as P;
      return prefix + parsed.pathname + String(p);
    });
}
"#;

#[test]
fn an_error_of_a_body_a_trial_checks_is_that_bodys_alone() {
    let src = format!(
        "{HANDLER}
export async function withScope<T>(fn: () => Promise<T>): Promise<T> {{
  const n: number = \"not a number\";
  console.log(n);
  return await fn();
}}

function main(): void {{}}

main();
"
    );
    let e = err_src(&src);
    assert_eq!(e.matches("error:").count(), 1, "{e}");
    assert!(e.contains("expected f64, found string"), "{e}");
    assert!(!e.contains("UrlError"), "{e}");
}

#[test]
fn without_that_error_the_closure_stores_its_rejections() {
    let src = format!(
        "{HANDLER}
export async function withScope<T>(fn: () => Promise<T>): Promise<T> {{
  return await fn();
}}

async function main(): Promise<void> {{
  const h = makeHandler<number>(\"x\");
  try {{
    console.log(await h(\"https://a.b/c\", 1));
  }} catch (e) {{
    console.log(\"failed\");
  }}
}}

main();
"
    );
    ok_src(&src);
}
