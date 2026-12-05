pub(super) fn physical_memory() -> Option<(u64, u64)> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    parse_meminfo(&meminfo)
}

fn parse_meminfo(meminfo: &str) -> Option<(u64, u64)> {
    let kib = |key| {
        let mut fields = meminfo
            .lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace();
        let value: u64 = fields.next()?.parse().ok()?;
        (fields.next()? == "kB").then_some(())?;
        value.checked_mul(1024)
    };
    Some((kib("MemTotal:")?, kib("MemAvailable:")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_meminfo_uses_available_pages_and_rejects_missing_or_invalid_values() {
        assert_eq!(
            parse_meminfo("MemTotal: 1048576 kB\nMemFree: 64 kB\nMemAvailable: 524288 kB\n"),
            Some((1024 * 1024 * 1024, 512 * 1024 * 1024))
        );
        assert_eq!(parse_meminfo("MemTotal: 10 kB\nMemFree: 4 kB"), None);
        assert_eq!(parse_meminfo("MemTotal: 10 kB\nMemAvailable: 2 MB"), None);
        assert_eq!(
            parse_meminfo("MemTotal: 18446744073709551615 kB\nMemAvailable: 2 kB"),
            None
        );
    }
}
