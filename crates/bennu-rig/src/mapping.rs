//! A read-only shared mapping of a whole file (`mmap`), for reading guest
//! RAM out of a `memory-backend-file` without copying it first, and where
//! such a file holds data at all ([`data_ranges`]). std has no binding for
//! `mmap` or `SEEK_DATA`; these calls are the only ones.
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
    fn lseek(fd: i32, off: i64, whence: i32) -> i64;
}

/// `<unistd.h>` and `<errno.h>` (Linux).
const SEEK_DATA: i32 = 3;
const SEEK_HOLE: i32 = 4;
const ENXIO: i32 = 6;

/// The byte ranges `[start, end)` of `file` that hold data, ascending
/// (`SEEK_DATA`/`SEEK_HOLE`). The rest are holes: never written, they read
/// as zero, and reading them through a mapping would allocate them. A
/// file system without hole support reports the whole file as data.
/// Moves `file`'s offset.
pub fn data_ranges(file: &File) -> io::Result<Vec<(u64, u64)>> {
    let len = i64::try_from(file.metadata()?.len()).map_err(io::Error::other)?;
    let fd = file.as_raw_fd();
    let mut out = Vec::new();
    let mut off = 0i64;
    while off < len {
        // SAFETY: lseek on a valid fd; results are checked.
        let data = unsafe { lseek(fd, off, SEEK_DATA) };
        if data < 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(ENXIO) {
                break; // only a hole is left
            }
            return Err(e);
        }
        // SAFETY: as above.
        let hole = unsafe { lseek(fd, data, SEEK_HOLE) };
        if hole < 0 {
            return Err(io::Error::last_os_error());
        }
        out.push((data as u64, hole as u64));
        off = hole;
    }
    Ok(out)
}

/// Whether byte `off` lies in one of `ranges` (ascending, disjoint, as
/// [`data_ranges`] returns them). Pure.
pub fn in_ranges(ranges: &[(u64, u64)], off: u64) -> bool {
    let i = ranges.partition_point(|&(_, end)| end <= off);
    ranges.get(i).is_some_and(|&(start, _)| start <= off)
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

    #[test]
    fn finds_the_data_between_holes() {
        use std::os::unix::fs::FileExt;
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/unit-tmp/holes-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let f = File::create(&p).unwrap();
        let mib = 1 << 20;
        f.set_len(4 * mib).unwrap();
        f.write_all_at(&[1u8; 4096], 2 * mib).unwrap();
        let r = data_ranges(&File::open(&p).unwrap()).unwrap();
        // Holes are file-system dependent; the data must be covered either way.
        assert!(in_ranges(&r, 2 * mib) && in_ranges(&r, 2 * mib + 4095));
        assert!(r.iter().all(|&(s, e)| s < e && e <= 4 * mib));
    }

    #[test]
    fn ranges_hold_their_start_not_their_end() {
        let r = [(4096, 8192), (16384, 20480)];
        assert!(!in_ranges(&r, 0));
        assert!(in_ranges(&r, 4096) && in_ranges(&r, 8191));
        assert!(!in_ranges(&r, 8192) && !in_ranges(&r, 12288));
        assert!(in_ranges(&r, 16384) && !in_ranges(&r, 20480));
        assert!(!in_ranges(&[], 0));
    }
}
