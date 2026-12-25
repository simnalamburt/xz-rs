/// Number of processors that this process can use, or zero when it is not
/// known. The standard library already takes the affinity mask and, on Linux,
/// the cgroup `cpu.max` into account, as `tuklib_cpucores.c` does.
pub fn tuklib_cpucores() -> u32 {
    match std::thread::available_parallelism() {
        Ok(n) => n.get() as u32,
        Err(_) => 0,
    }
}
