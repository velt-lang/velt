//! The C interface's rows of the hook table (velt/ffi, #3094, #2187): `Ptr<T>`, `CFunction<F>`,
//! `NativeCallback<F>`, `CStr` and the bytes `StrBytes` and `CString` arguments pass. Kept apart
//! from the rest of the table ([`super`]), which [`with_ffi_hooks`] gives on, with these rows after
//! it, to `with_inspect_hooks!`.

/// `with_inspect_hooks!` over the rows given, then the C interface's.
macro_rules! with_ffi_hooks {
    ($($rows:tt)*) => {
        with_inspect_hooks! {
            $($rows)*
            // ffi/ptr.velt: `Ptr<T>`, a C pointer, is `hir::TyKind::Ptr` (#3094); the declaration gives
            // its name, documentation and statics (`velt_sema` `resolve.rs`).
            ffi_ptr_type => ffi_ptr, "Ptr", type_kind;
            /// A pointer as `console.log` and `inspect` show it, `Ptr(0x…)` (`velt_vir` `glue/format.rs`).
            ffi_ptr_push => ffi_ptr, "ptrPush", sig((&mut string, u64) -> void), lowered;
            // ffi/c_function.velt: `CFunction<F>`, a C function pointer, is `hir::TyKind::Ptr` of the
            // function type `F` (#2187 step 5); the declaration gives its name and documentation.
            ffi_c_function_type => ffi_c_function, "CFunction", type_kind;
            // ffi/native_callback.velt, ffi/callback_slots.velt: `NativeCallback<F>` (#2187 step 5).
            /// `new NativeCallback<F>(closure)` as sema makes it (velt_sema `body/expr/native_callback.rs`).
            ffi_native_callback_of => ffi_native_callback, "nativeCallbackOf", sig(<A, B>(usize, usize, move B, bool, bool, usize, usize, usize, &string) -> NativeCallback(A));
            /// A trampoline's first step (velt_vir `lower/c_callback.rs`): the slot, a queued entry + 1, or 0.
            ffi_callback_enter => ffi_callback_slots, "callbackEnter", sig((usize, usize) -> usize), lowered, constructs(NativeCallback);
            /// A queued call whose `CStr` arguments were sized: its entry + 1, or 0.
            ffi_callback_queue => ffi_callback_slots, "callbackQueue", sig((usize, usize) -> usize), lowered, constructs(NativeCallback);
            /// Where a queued call's bytes start: its `CStr` arguments' copies.
            ffi_callback_bytes => ffi_callback_slots, "callbackBytes", sig((usize) -> usize), lowered, constructs(NativeCallback);
            /// The end of a call `callbackEnter` let run.
            ffi_callback_leave => ffi_callback_slots, "callbackLeave", sig((usize) -> void), lowered, constructs(NativeCallback);
            /// A queued call's entry is filled.
            ffi_callback_publish => ffi_callback_slots, "callbackPublish", sig((usize, usize) -> void), lowered, constructs(NativeCallback);
            /// ffi/c_str.velt: the `string` copy of a `CStr` C passed (velt_vir `lower/c_thunk.rs`).
            ffi_c_str_read => ffi_c_str, "cStrToString", sig((usize) -> string), lowered, constructs(CFunction, NativeCallback);
            /// The `string | null` copy of a `CStr | null` C passed.
            ffi_c_str_read_or_null => ffi_c_str, "cStrToStringOrNull", sig((usize) -> or_null(string)), lowered, constructs(CFunction, NativeCallback);
            /// A `CStr`'s bytes and its copy into a queued call's bytes, on C's thread.
            ffi_c_str_size => ffi_c_str, "cStrSize", sig((usize) -> usize), lowered, constructs(NativeCallback);
            ffi_c_str_put => ffi_c_str, "cStrPut", sig((usize, usize, usize) -> usize), lowered, constructs(NativeCallback);
            // ffi/str_bytes.velt: the string whose bytes a `StrBytes` argument passes.
            ffi_str_bytes_of => ffi_str_bytes, "strBytesOf", sig((move string) -> string), lowered;
            // ffi/c_string.velt: the bytes a `CString` argument passes.
            ffi_c_string_bytes => ffi_c_string, "cStringBytes", sig((&CString) -> [u8]), lowered;
            // ffi/native_handle.velt: a `NativeHandle` passed for a C function's `Ptr<T>` parameter
            // (#2187 step 6, velt_vir `lower/c_handles.rs`): its pointer, entered for the call (0 when
            // it was closed: `handleClosed` throws `HandleClosed`), then the call's end.
            ffi_handle_enter => ffi_native_handle, "handleEnter", sig((usize) -> usize), lowered;
            ffi_handle_leave => ffi_native_handle, "handleLeave", sig((usize) -> void), lowered;
            // The end of a call given several: their blocks in memory, and how many.
            ffi_handles_leave => ffi_native_handle, "handlesLeave", sig((usize, usize) -> void), lowered;
            ffi_handle_closed => ffi_native_handle, "handleClosed", sig(() -> void throws HandleClosed), lowered;
        }
    };
}
