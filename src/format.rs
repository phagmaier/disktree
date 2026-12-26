const GIGABYTE: f64 = 1e9;
const MEGABYTE: f64 = 1e6;
const KILOBYTE: f64 = 1e3;

pub fn size(bytes: u64) -> String {
    let gigabytes = bytes as f64 / GIGABYTE;
    if gigabytes >= 100.0 {
        format!("{gigabytes:.0} GB")
    } else if gigabytes >= 1.0 {
        format!("{gigabytes:.1} GB")
    } else if bytes == 0 || bytes as f64 >= MEGABYTE {
        format!("{:.0} MB", bytes as f64 / MEGABYTE)
    } else {
        format!("{:.0} KB", (bytes as f64 / KILOBYTE).max(1.0))
    }
}

pub fn whole_gigabytes(bytes: u64) -> String {
    format!("{:.0} GB", bytes as f64 / GIGABYTE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_files_never_read_as_nothing() {
        assert_eq!(size(0), "0 MB");
        assert_eq!(size(7), "1 KB");
        assert_eq!(size(36_864), "37 KB");
        assert_eq!(size(1_200_000), "1 MB");
        assert_eq!(size(2_500_000_000), "2.5 GB");
    }
}
