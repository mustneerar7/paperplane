/// A file's size in decimal units, as Finder counts: `512 bytes`, `340 KB`, `1.2 MB`.
pub(crate) fn format_size(bytes: u64) -> String {
    // What rounds to 1000 KB is shown as 1.0 MB.
    if bytes >= 999_500 {
        let tenths = bytes.saturating_add(50_000) / 100_000;
        return format!("{}.{} MB", tenths / 10, tenths % 10);
    }
    match bytes {
        1 => "1 byte".to_owned(),
        0..1000 => format!("{bytes} bytes"),
        _ => format!("{} KB", (bytes + 500) / 1000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_rounded_in_decimal_units() {
        for (bytes, shown) in [
            (0, "0 bytes"),
            (1, "1 byte"),
            (999, "999 bytes"),
            (1000, "1 KB"),
            (340_499, "340 KB"),
            (999_499, "999 KB"),
            (999_500, "1.0 MB"),
            (1_249_999, "1.2 MB"),
            (25_000_000, "25.0 MB"),
        ] {
            assert_eq!(format_size(bytes), shown);
        }
    }
}
