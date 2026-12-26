const GIGABYTE: f64 = 1e9;
const MEGABYTE: f64 = 1e6;

pub fn size(bytes: u64) -> String {
    let gigabytes = bytes as f64 / GIGABYTE;
    if gigabytes >= 100.0 {
        format!("{gigabytes:.0} GB")
    } else if gigabytes >= 1.0 {
        format!("{gigabytes:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / MEGABYTE)
    }
}

pub fn whole_gigabytes(bytes: u64) -> String {
    format!("{:.0} GB", bytes as f64 / GIGABYTE)
}
