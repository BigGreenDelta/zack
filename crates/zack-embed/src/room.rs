//! How much memory this process may still take.
use std::fs::read_to_string;

/// The smaller of what the machine has left and what the container may still use.
/// `None` where neither is known.
pub fn free_memory() -> Option<u64> {
    let number = |path: &str| read_to_string(path).ok()?.trim().parse::<u64>().ok();
    let machine = read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| available(&text));
    // The file cache counts as used in a container but is given back under pressure.
    let used = |now: u64, stat: &str| {
        let text = read_to_string(stat).unwrap_or_default();
        now.saturating_sub(cache(&text))
    };
    let v2 = || {
        let limit = number("/sys/fs/cgroup/memory.max")?;
        let now = number("/sys/fs/cgroup/memory.current")?;
        Some(limit.saturating_sub(used(now, "/sys/fs/cgroup/memory.stat")))
    };
    let v1 = || {
        let limit = number("/sys/fs/cgroup/memory/memory.limit_in_bytes")?;
        let now = number("/sys/fs/cgroup/memory/memory.usage_in_bytes")?;
        Some(limit.saturating_sub(used(now, "/sys/fs/cgroup/memory/memory.stat")))
    };
    machine.into_iter().chain(v2().or_else(v1)).min()
}
fn available(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kilobytes << 10)
}
fn cache(stat: &str) -> u64 {
    let line = stat.lines().find_map(|l| {
        l.strip_prefix("inactive_file ")
            .or(l.strip_prefix("total_inactive_file "))
    });
    line.and_then(|n| n.trim().parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_what_linux_reports() {
        let text = "MemTotal: 8000 kB\nMemFree: 10 kB\nMemAvailable:    2048 kB\n";
        assert_eq!(available(text), Some(2 << 20));
        assert_eq!(available("MemTotal: 1 kB"), None);
        assert_eq!(cache("anon 5\ninactive_file 4096\nactive_file 1\n"), 4096);
        assert_eq!(cache(""), 0);
    }
}
