//! A read-only shared mapping of a whole file (`mmap`), for reading guest
//! RAM out of a `memory-backend-file` without copying it first. std has no
//! binding for `mmap`; these two calls are the only ones.
//!
//! The mapped memory is the guest's RAM: QEMU writes it while the guest
//! runs. Read it only while the guest is stopped; a slice taken while it
//! runs can change under the reader.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;

/// `<sys/mman.h>` (Linux, x86-64).
const PROT_READ: i32 = 1;
const MAP_SHARED: i32 = 1;
const MAP_FAILED: *mut u8 = usize::MAX as *mut u8;

unsafe extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
}

pub struct Mapped {
    ptr: *mut u8,
    len: usize,
}

impl Mapped {
    /// Map all of `file` read-only and shared. An empty file is refused
    /// (`mmap` of length 0 fails anyway).
    pub fn read_only(file: &File) -> io::Result<Mapped> {
        let len = usize::try_from(file.metadata()?.len()).map_err(io::Error::other)?;
        if len == 0 {
            return Err(io::Error::other("cannot map an empty file"));
        }
        // SAFETY: a fresh mapping of a valid fd; the result is checked.
        let ptr = unsafe {
            mmap(
                std::ptr::null_mut(),
                len,
                PROT_READ,
                MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if ptr == MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Mapped { ptr, len })
    }

    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: `ptr..ptr+len` is mapped readable until drop.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

// SAFETY: a read-only mapping owned by this value; nothing aliases it mutably
// in this process.
unsafe impl Send for Mapped {}
unsafe impl Sync for Mapped {}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `read_only`, unmapped once.
        unsafe {
            munmap(self.ptr, self.len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn maps_what_the_file_holds() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/unit-tmp/mapping-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut f = File::create(&p).unwrap();
        f.write_all(&[7u8; 8192]).unwrap();
        let m = Mapped::read_only(&File::open(&p).unwrap()).unwrap();
        assert_eq!(m.as_slice().len(), 8192);
        assert!(m.as_slice().iter().all(|&b| b == 7));
        let empty = p.with_extension("empty");
        File::create(&empty).unwrap();
        assert!(Mapped::read_only(&File::open(&empty).unwrap()).is_err());
    }
}
