//! The machine's memory from `/proc/meminfo` (Linux and Android both have it; an app may read it).

/// Physical and available memory, in bytes, or `None` when the file cannot be read or says neither.
pub fn machine_memory() -> Option<styk_services::memory::MachineMemory> {
    parse(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// `MemTotal` and `MemAvailable` (kibibytes in the file; `MemFree` when an old kernel has no `MemAvailable`).
pub fn parse(text: &str) -> Option<styk_services::memory::MachineMemory> {
    let field = |name: &str| {
        text.lines().find_map(|line| {
            let rest = line.strip_prefix(name)?.strip_prefix(':')?;
            let mut words = rest.split_whitespace();
            let value: u64 = words.next()?.parse().ok()?;
            let unit = match words.next() {
                Some("kB") | None => 1024,
                Some(_) => return None,
            };
            value.checked_mul(unit)
        })
    };
    let physical = field("MemTotal")?;
    let available = field("MemAvailable").or_else(|| field("MemFree"))?;
    Some(styk_services::memory::MachineMemory { physical, available: available.min(physical) })
}
