//! Linux cgroup v2 `memory.max`.
//!
//! C has `cpu.max` here too. `tuklib_cpucores` asks
//! `std::thread::available_parallelism`, which already reads it.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const SYS_FS_CGROUP: &str = "/sys/fs/cgroup";

/// The lowest `memory.max` that applies to this process, or `None` when there
/// is no limit or it cannot be read.
pub(crate) fn tuklib_cgroup_memory_max() -> Option<u64> {
    // Miri isolates the file system by default.
    if cfg!(miri) {
        return None;
    }
    let cgroup = std::fs::read("/proc/self/cgroup").ok()?;
    memory_max_from(Path::new(SYS_FS_CGROUP), &cgroup)
}

/// `cgroup` holds the contents of `/proc/self/cgroup`, and `mount` is where
/// the cgroup v2 hierarchy is mounted.
fn memory_max_from(mount: &Path, cgroup: &[u8]) -> Option<u64> {
    let group = cgroup_v2_path(cgroup)?;

    // The root cgroup has no memory.max, so `ancestors` stops above it: it
    // ends with the empty path. A controller file is also missing where the
    // controller was not enabled for that part of the subtree, and an
    // ancestor can still impose a limit then.
    group
        .ancestors()
        .take_while(|path| !path.as_os_str().is_empty())
        .filter_map(|path| std::fs::read(mount.join(path).join("memory.max")).ok())
        .filter_map(|contents| parse_memory_max(&contents))
        .min()
}

/// The path of the process's cgroup without its leading slash. Only cgroup v2
/// is supported, where the file holds the single line `0::/path`.
fn cgroup_v2_path(cgroup: &[u8]) -> Option<&Path> {
    let path = cgroup.strip_prefix(b"0::/")?;
    let end = path.iter().position(|&byte| byte == b'\n')?;
    let path = &path[..end];

    // These should not occur, but check it anyway, because the path is about
    // to be appended to the mount point.
    if path.starts_with(b"/") || path.contains(&0) || path.split(|&b| b == b'/').any(|c| c == b"..")
    {
        return None;
    }
    Some(Path::new(OsStr::from_bytes(path)))
}

/// `memory.max` holds one line with either a number of bytes or `max`. Zero is
/// not a sensible limit.
fn parse_memory_max(contents: &[u8]) -> Option<u64> {
    let line = contents.strip_suffix(b"\n")?;
    let value = core::str::from_utf8(line).ok()?.parse().ok()?;
    (value != 0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_memory_max() {
        assert_eq!(parse_memory_max(b"1073741824\n"), Some(1 << 30));
        assert_eq!(parse_memory_max(b"max\n"), None);
        assert_eq!(parse_memory_max(b"0\n"), None);
        assert_eq!(parse_memory_max(b"\n"), None);
        assert_eq!(parse_memory_max(b""), None);
        assert_eq!(parse_memory_max(b"12x\n"), None);
        assert_eq!(parse_memory_max(b"99999999999999999999999\n"), None);
        // A partial read must not become a lower limit.
        assert_eq!(parse_memory_max(b"1073"), None);
    }

    #[test]
    fn parses_proc_self_cgroup() {
        let parse = |bytes| cgroup_v2_path(bytes).map(|path| path.to_str().unwrap());
        assert_eq!(parse(b"0::/\n"), Some(""));
        assert_eq!(parse(b"0::/a/b\n"), Some("a/b"));
        assert_eq!(parse(b"0::/a..b/c\n"), Some("a..b/c"));
        assert_eq!(parse(b"0::/a"), None);
        assert_eq!(parse(b"0::a\n"), None);
        assert_eq!(parse(b"0::/../a\n"), None);
        assert_eq!(parse(b"0::/a/..\n"), None);
        assert_eq!(parse(b"0:://etc\n"), None);
        // cgroup v1, alone or beside v2
        assert_eq!(parse(b"4:memory:/a\n0::/a\n"), None);
        assert_eq!(parse(b""), None);
    }

    #[test]
    #[cfg_attr(miri, ignore = "uses the file system")]
    fn takes_the_lowest_limit_up_the_hierarchy() {
        let mount = std::env::temp_dir().join(format!("xz-core-cgroup-{}", std::process::id()));
        let leaf = mount.join("a/b/c");
        std::fs::create_dir_all(&leaf).unwrap();
        // The root is not a limit even when a file is there.
        std::fs::write(mount.join("memory.max"), "1\n").unwrap();
        let limit = || memory_max_from(&mount, b"0::/a/b/c\n");

        assert_eq!(limit(), None);
        std::fs::write(mount.join("a/memory.max"), "5000\n").unwrap();
        // b and c have no file, as when the controller is not enabled there.
        assert_eq!(limit(), Some(5000));
        std::fs::write(leaf.join("memory.max"), "7000\n").unwrap();
        assert_eq!(limit(), Some(5000));
        std::fs::write(mount.join("a/b/memory.max"), "max\n").unwrap();
        std::fs::write(leaf.join("memory.max"), "3000\n").unwrap();
        assert_eq!(limit(), Some(3000));
        assert_eq!(memory_max_from(&mount, b"0::/\n"), None);

        std::fs::remove_dir_all(&mount).unwrap();
    }
}
