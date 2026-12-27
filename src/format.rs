use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};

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

pub fn share(share: f64) -> String {
    let percent = share * 100.0;
    if percent < 10.0 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

pub fn used_percent(used: u64, capacity: u64) -> String {
    let fraction = used as f64 / capacity as f64;
    if used < capacity && fraction >= 0.995 {
        if fraction >= 0.99995 {
            return ">99.99%".to_owned();
        }
        return format!("{:.2}%", fraction * 100.0);
    }
    share(fraction)
}

pub fn local_day(time: Timestamp) -> String {
    let date = ZonedDateTime::new(time, TimeZone::system());
    day(&date, &ZonedDateTime::now())
}

fn day(date: &ZonedDateTime, today: &ZonedDateTime) -> String {
    let pattern = if date.year() == today.year() {
        "%-d %b"
    } else {
        "%-d %b %Y"
    };
    date.strftime(pattern).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_name_the_year_only_when_it_differs() {
        let at = |text: &str| {
            let timestamp: Timestamp = text.parse().unwrap();
            ZonedDateTime::new(timestamp, TimeZone::UTC)
        };
        let today = at("2027-01-02T12:00:00Z");
        assert_eq!(day(&at("2027-01-01T12:00:00Z"), &today), "1 Jan");
        assert_eq!(day(&at("2026-12-19T12:00:00Z"), &today), "19 Dec 2026");
    }

    #[test]
    fn small_files_never_read_as_nothing() {
        assert_eq!(size(0), "0 MB");
        assert_eq!(size(7), "1 KB");
        assert_eq!(size(36_864), "37 KB");
        assert_eq!(size(1_200_000), "1 MB");
        assert_eq!(size(2_500_000_000), "2.5 GB");
    }
}
