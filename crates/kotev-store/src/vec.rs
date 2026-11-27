//! Registers the sqlite-vec extension on one connection. This is the crate's only `unsafe`.

use std::ffi::{c_char, c_int};

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use rusqlite::Connection;
use rusqlite::ffi;

type ExtensionInit =
    unsafe extern "C" fn(*mut ffi::sqlite3, *mut *mut c_char, *const ffi::sqlite3_api_routines) -> c_int;

/// Adds the `vec0` virtual table module to this connection only, not to every connection the
/// process opens later, which is what `sqlite3_auto_extension` would do.
#[allow(unsafe_code, reason = "the C entry point of sqlite-vec has no safe binding")]
pub(crate) fn register(conn: &Connection) -> PortResult<()> {
    let mut message: *mut c_char = std::ptr::null_mut();
    // SAFETY: `sqlite3_vec_init` is the standard extension entry point
    // `int (sqlite3*, char**, const sqlite3_api_routines*)`; the crate declares it without
    // arguments, so the pointer is cast back to that exact signature. sqlite-vec is compiled
    // with SQLITE_CORE, so it calls the SQLCipher build linked into this binary and ignores the
    // routines pointer, which may therefore be null. `conn.handle()` is a live connection that
    // `conn` keeps open for the whole call. On failure SQLite allocates `message`, and it is
    // released below with `sqlite3_free`.
    let code = unsafe {
        let init = std::mem::transmute::<*const (), ExtensionInit>(sqlite_vec::sqlite3_vec_init as *const ());
        let code = init(conn.handle(), &raw mut message, std::ptr::null());
        if !message.is_null() {
            ffi::sqlite3_free(message.cast());
        }
        code
    };
    if code == ffi::SQLITE_OK {
        Ok(())
    } else {
        Err(PortError::new(PortErrorKind::Unavailable, "the vector index extension did not load"))
    }
}
