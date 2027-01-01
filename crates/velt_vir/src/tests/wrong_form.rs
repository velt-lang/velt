//! A function that is given on by another form than its callers go by is an error that names it and its
//! place, in every build (`lower/stored_forms.rs`), and not a program that calls it wrong.

use crate::lower::stored_forms::LEAVE_OUT;

/// `go` makes a value of itself whose type, by `other`, may throw by itself.
const SRC: &str = "const other: (i: number) => Promise<string> = (i) => {
  if (i > 5) { throw new Error(\"no\"); }
  return Promise.resolve(\"o\");
};
async function around(all: string[]): Promise<string> {
  const go = async (i: number): Promise<string> => {
    const next = () => go(i + 1);
    return i < all.length ? await next() : \"end\";
  };
  return await go(0);
}
async function main() { console.log(await around([\"a\"]), await other(1)); }
";

#[test]
fn a_function_of_another_form_is_an_error_with_its_name_and_place() {
    let program = super::std_src::check_src(SRC);
    let lower = || crate::lower_checked(&program, &Default::default());
    if let Err(errors) = lower() {
        panic!("as it is made: {errors:#?}");
    }
    LEAVE_OUT.set(true);
    let wrong = lower();
    LEAVE_OUT.set(false);
    let Err(errors) = wrong else {
        panic!("the function is called by another form than it has, and nothing says so");
    };
    let [error] = &errors[..] else {
        panic!("{errors:#?}");
    };
    assert_eq!(
        error.message,
        "a function written in `around` would be called in another way than it is made: a fault in velt, \
         not in this program"
    );
    let span = error.labels[0].span;
    let place = &SRC[span.lo as usize..span.hi as usize];
    assert!(place.starts_with("const go = async"), "{place}");
    assert!(error.notes[0].starts_with("please report it"), "{error:#?}");
}

/// The same of a function that a save has built again: its next version isn't spliced into the running one.
#[test]
fn a_save_that_makes_one_is_built_whole() {
    let (before, sm) = super::std_src::check_src_map(SRC, None);
    let edited = SRC.replace("\"end\"", "\"END\"");
    let (after, now) = super::std_src::check_src_map(&edited, None);
    let opts = |sm| crate::LowerOptions {
        source_map: Some(sm),
        ..Default::default()
    };
    let file = (after.defs.iter())
        .find_map(|d| match d {
            velt_sema::hir::Def::Fn(f) if f.name.ends_with("around") => Some(f.span.file),
            _ => None,
        })
        .expect("the program's own function");
    for left_out in [false, true] {
        let kept = crate::KeptLowering::lower(Box::new(before.clone()), &opts(&sm));
        let Ok((_, _, kept)) = kept else {
            panic!("not lowered");
        };
        LEAVE_OUT.set(left_out);
        let spliced = kept.splice(Box::new(after.clone()), None, (&[file], None), &opts(&now));
        LEAVE_OUT.set(false);
        let why = spliced.err().map(|(why, _)| why);
        let said = why
            .as_ref()
            .is_some_and(|w| w.contains("called in another way"));
        assert_eq!(said, left_out, "{why:?}");
        assert_eq!(why.is_some(), left_out, "{why:?}");
    }
}
