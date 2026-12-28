//! `velt dev --control` keeps its input and output to itself: from [`take`] on, whatever this
//! process or one it starts reads as standard input is empty, and what it prints to standard output
//! goes to standard error.

use std::fs::File;
use std::io;

/// This process's input and output, out of reach of everything else in it and of its children.
#[cfg(unix)]
pub fn take() -> io::Result<(File, File)> {
    use std::os::fd::{AsRawFd, FromRawFd};
    let own = |fd: libc::c_int| {
        // SAFETY: a plain system call; the new descriptor is this `File`'s alone.
        match unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) } {
            -1 => Err(io::Error::last_os_error()),
            fd => Ok(unsafe { File::from_raw_fd(fd) }),
        }
    };
    let (input, output) = (own(0)?, own(1)?);
    // Some starters hand over an input that doesn't block: with nothing in it, it would seem to be at
    // its end. SAFETY: plain system calls on a descriptor that is open.
    unsafe {
        let flags = libc::fcntl(input.as_raw_fd(), libc::F_GETFL);
        if flags != -1 && flags & libc::O_NONBLOCK != 0 {
            libc::fcntl(input.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK);
        }
    }
    let null = File::open("/dev/null")?;
    for (from, to) in [(null.as_raw_fd(), 0), (2, 1)] {
        // SAFETY: plain system calls on descriptors that are open.
        if unsafe { libc::dup2(from, to) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok((input, output))
}

#[cfg(windows)]
pub fn take() -> io::Result<(File, File)> {
    use std::os::windows::io::{AsHandle, AsRawHandle, IntoRawHandle};
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{
        GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    let (stdin, stdout) = (io::stdin(), io::stdout());
    let input = File::from(stdin.as_handle().try_clone_to_owned()?);
    let output = File::from(stdout.as_handle().try_clone_to_owned()?);
    // Open for the life of the process, as a standard handle is.
    let null = File::open("NUL")?.into_raw_handle();
    // SAFETY: the handles are this process's own and open.
    let set = unsafe {
        // The originals stay open: no child is to hold the other's end of a pipe.
        SetHandleInformation(stdin.as_raw_handle(), HANDLE_FLAG_INHERIT, 0);
        SetHandleInformation(stdout.as_raw_handle(), HANDLE_FLAG_INHERIT, 0);
        SetStdHandle(STD_INPUT_HANDLE, null) != 0
            && SetStdHandle(STD_OUTPUT_HANDLE, GetStdHandle(STD_ERROR_HANDLE)) != 0
    };
    match set {
        true => Ok((input, output)),
        false => Err(io::Error::last_os_error()),
    }
}
