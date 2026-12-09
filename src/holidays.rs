use chrono::{Datelike, NaiveDate, Weekday};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolidayEntry {
    pub date_ymd: String,
    pub title: String,
}

pub fn us_holidays_for_year(year: i32) -> Vec<HolidayEntry> {
    let mut out = Vec::new();
    let mut add = |d: Option<NaiveDate>, name: &str| {
        if let Some(date) = d {
            out.push(HolidayEntry {
                date_ymd: date.format("%Y-%m-%d").to_string(),
                title: name.to_string(),
            });
        }
    };

    add(NaiveDate::from_ymd_opt(year, 1, 1), "New Year's Day");
    add(nth_weekday(year, 1, Weekday::Mon, 3), "MLK Jr. Day");
    add(NaiveDate::from_ymd_opt(year, 2, 14), "Valentine's Day");
    add(nth_weekday(year, 2, Weekday::Mon, 3), "Presidents' Day");
    add(easter_sunday(year), "Easter Sunday");
    add(nth_weekday(year, 5, Weekday::Sun, 2), "Mother's Day");
    add(last_weekday(year, 5, Weekday::Mon), "Memorial Day");
    add(NaiveDate::from_ymd_opt(year, 6, 19), "Juneteenth");
    add(nth_weekday(year, 6, Weekday::Sun, 3), "Father's Day");
    add(NaiveDate::from_ymd_opt(year, 7, 4), "Independence Day");
    add(nth_weekday(year, 9, Weekday::Mon, 1), "Labor Day");
    add(nth_weekday(year, 10, Weekday::Mon, 2), "Indigenous Peoples' Day");
    add(NaiveDate::from_ymd_opt(year, 10, 31), "Halloween");
    add(NaiveDate::from_ymd_opt(year, 11, 11), "Veterans Day");
    add(nth_weekday(year, 11, Weekday::Thu, 4), "Thanksgiving Day");
    add(NaiveDate::from_ymd_opt(year, 12, 24), "Christmas Eve");
    add(NaiveDate::from_ymd_opt(year, 12, 25), "Christmas Day");
    add(NaiveDate::from_ymd_opt(year, 12, 31), "New Year's Eve");

    out
}

fn nth_weekday(year: i32, month: u32, wd: Weekday, n: u32) -> Option<NaiveDate> {
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    let diff = (wd.num_days_from_monday() as i32 - first.weekday().num_days_from_monday() as i32).rem_euclid(7) as u32;
    let day = 1 + diff + (n - 1) * 7;
    NaiveDate::from_ymd_opt(year, month, day)
}

fn last_weekday(year: i32, month: u32, wd: Weekday) -> Option<NaiveDate> {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    let last = NaiveDate::from_ymd_opt(ny, nm, 1)?.pred_opt()?;
    let diff = (last.weekday().num_days_from_monday() as i32 - wd.num_days_from_monday() as i32).rem_euclid(7) as u32;
    NaiveDate::from_ymd_opt(year, month, last.day() - diff)
}

fn easter_sunday(year: i32) -> Option<NaiveDate> {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = ((h + l - 7 * m + 114) / 31) as u32;
    let day = (((h + l - 7 * m + 114) % 31) + 1) as u32;
    NaiveDate::from_ymd_opt(year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_2026_us_holidays_accuracy() {
        let list = us_holidays_for_year(2026);
        let has = |ymd: &str, name: &str| list.iter().any(|h| h.date_ymd == ymd && h.title == name);
        assert!(has("2026-04-05", "Easter Sunday"));
        assert!(has("2026-05-25", "Memorial Day"));
        assert!(has("2026-09-07", "Labor Day"));
        assert!(has("2026-11-26", "Thanksgiving Day"));
        assert!(has("2026-12-25", "Christmas Day"));
    }
}
