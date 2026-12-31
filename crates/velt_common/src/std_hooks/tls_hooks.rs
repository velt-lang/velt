//! The TLS server's and client's rows of the hook table (#2392): std/net/tls/fd_server.velt and
//! fd_client.velt, which `listenTls`, `connectTls` and `fetch`'s `https:` call by role, so a
//! program loads them only where live code reaches them. They can't be served in the middle of a
//! check (velt_loader's (a1) rule), so a demand of one is refused and the program is checked again
//! with it up front (veltc `sema_stage`). Kept apart from the rest of the table ([`super`]), which
//! [`with_tls_hooks`] gives on, with these rows after it, to `with_promise_hooks!`.

/// `with_promise_hooks!` over the rows given, then the TLS server's and client's.
macro_rules! with_tls_hooks {
    ($($rows:tt)*) => {
        with_promise_hooks! {
            $($rows)*
            sched_tls_listen => net_tls_fd_server, "tlsListen", sig(async (move string, move string, move string, move string, u64) -> IoResult(u64));
            sched_tls_connect => net_tls_fd_client, "tlsConnect", sig(async (move string, move string, move string, move string) -> IoResult(u64));
            sched_tls_handshake => net_tls_fd_client, "tlsHandshake", sig(async (u64, move string, move string, move string, i64, move or_null(AbortSignal)) -> IoResult(u64));
            // The TLS engine behind a handle (std/net/tls/engine_handle.velt), which the streams of
            // both call: prebuilt, one object for the three modules (`prebuilt::object_of`).
            tls_open_client => net_tls_engine_client, "openClient", sig((&string, &string, &string, &string) -> u64), prebuilt;
            tls_new_server => net_tls_engine_server, "newServer", sig((&string, &string, &string) -> u64), prebuilt;
            tls_server_ready => net_tls_engine_server, "serverReady", sig((u64) -> bool), prebuilt;
            tls_server_error => net_tls_engine_server, "serverError", sig((u64) -> string), prebuilt;
            tls_open_server => net_tls_engine_server, "openServer", sig((u64) -> u64), prebuilt;
            tls_free_server => net_tls_engine_server, "freeServer", sig((u64) -> void), prebuilt;
            tls_step => net_tls_engine_handle, "step", sig((u64, i64) -> i64), prebuilt;
            tls_ready => net_tls_engine_handle, "ready", sig((u64, i64) -> i64), prebuilt;
            tls_fill => net_tls_engine_handle, "fill", sig((u64, i64) -> i64), prebuilt;
            tls_seal => net_tls_engine_handle, "seal", sig((u64, usize, usize) -> i64), prebuilt;
            tls_keep => net_tls_engine_handle, "keep", sig((u64, usize, usize) -> void), prebuilt;
            tls_stage => net_tls_engine_handle, "stage", sig(() -> usize), prebuilt;
            tls_rest => net_tls_engine_handle, "rest", sig((u64) -> bool), prebuilt;
            tls_shut => net_tls_engine_handle, "shut", sig((u64) -> i64), prebuilt;
            tls_alpn => net_tls_engine_handle, "alpn", sig((u64) -> string), prebuilt;
            tls_error_code => net_tls_engine_handle, "errorCode", sig((u64) -> string), prebuilt;
            tls_error_text => net_tls_engine_handle, "errorText", sig((u64) -> string), prebuilt;
            tls_error_is_cut => net_tls_engine_handle, "errorIsCut", sig((u64) -> bool), prebuilt;
            tls_free => net_tls_engine_handle, "free", sig((u64) -> void), prebuilt;
        }
    };
}
