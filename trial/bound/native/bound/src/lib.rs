#![allow(non_camel_case_types, non_upper_case_globals)]
mod c {
    include!(concat!(env!("OUT_DIR"), "/bindings.rs"));
}
#[no_mangle]
pub extern "C" fn bound_seconds() -> i64 {
    let mut at = c::timeval { tv_sec: 0, tv_usec: 0 };
    // SAFETY: `at` outlives the call.
    unsafe { c::bound_fill(&mut at) };
    at.tv_sec as i64
}
#[no_mangle]
pub extern "C" fn bound_simulator() -> i32 {
    // SAFETY: takes nothing.
    unsafe { c::bound_is_simulator() }
}
