/// Amount of physical memory in bytes, or zero when it is not known.
///
/// On Linux, a lower cgroup v2 `memory.max` is returned instead: reaching it
/// triggers the OOM killer just like running out of real memory does.
pub fn tuklib_physmem() -> u64 {
    #[cfg(target_os = "macos")]
    {
        let mut memsize: u64 = 0;
        let mut len = core::mem::size_of::<u64>() as libc::size_t;
        let mut mib: [libc::c_int; 2] = [libc::CTL_HW, libc::HW_MEMSIZE];
        if unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                2,
                &mut memsize as *mut u64 as *mut libc::c_void,
                &mut len,
                core::ptr::null_mut(),
                0,
            )
        } == 0
        {
            return memsize;
        }
        0
    }
    #[cfg(target_os = "linux")]
    {
        let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if pages > 0 && page_size > 0 {
            let physmem = (pages as u64).wrapping_mul(page_size as u64);
            return match super::tuklib_cgroup::tuklib_cgroup_memory_max() {
                Some(memory_max) => physmem.min(memory_max),
                None => physmem,
            };
        }
        0
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        let mut meminfo: MEMORYSTATUSEX = unsafe { core::mem::zeroed() };
        meminfo.dwLength = core::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut meminfo) } != 0 {
            return meminfo.ullTotalPhys;
        }
        0
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        0
    }
}
