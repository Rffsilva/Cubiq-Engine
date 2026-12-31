//! The calendar of a UTC time, for `game.date`: weekly resets, daily
//! quests, a shop that opens on Saturdays.

/// A moment in UTC, with its ISO week (weeks start on Monday; week 1 holds
/// the year's first Thursday).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: f64,
    /// 1 Monday to 7 Sunday.
    pub weekday: u32,
    /// 1 to 366.
    pub yearday: u32,
    /// 1 to 53, of `week_year`.
    pub week: u32,
    pub week_year: i64,
    /// Monday 00:00 of its week, seconds since 1970: the same number all
    /// week, a new one each week.
    pub week_start: f64,
    /// 00:00 of its day, seconds since 1970.
    pub day_start: f64,
}

/// Year, month and day of a day counted from 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The day counted from 1970-01-01 of a date.
fn days_of(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// 1 Monday to 7 Sunday.
fn weekday(days: i64) -> u32 {
    ((days + 3).rem_euclid(7) + 1) as u32
}

fn weeks_in(y: i64) -> u32 {
    let jan1 = weekday(days_of(y, 1, 1));
    if jan1 == 4 || (leap(y) && jan1 == 3) { 53 } else { 52 }
}

impl Date {
    /// `t`: seconds since 1970-01-01 in UTC.
    pub fn of(t: f64) -> Self {
        let days = (t / 86_400.0).floor() as i64;
        let rest = t - days as f64 * 86_400.0;
        let (year, month, day) = civil(days);
        let wd = weekday(days);
        let yearday = (days - days_of(year, 1, 1) + 1) as u32;
        let w = (yearday as i64 - wd as i64 + 10) / 7;
        let (week, week_year) = if w < 1 {
            (weeks_in(year - 1), year - 1)
        } else if w as u32 > weeks_in(year) {
            (1, year + 1)
        } else {
            (w as u32, year)
        };
        Self {
            year,
            month,
            day,
            hour: (rest / 3600.0) as u32,
            minute: ((rest % 3600.0) / 60.0) as u32,
            second: rest % 60.0,
            weekday: wd,
            yearday,
            week,
            week_year,
            week_start: (days - (wd as i64 - 1)) as f64 * 86_400.0,
            day_start: days as f64 * 86_400.0,
        }
    }
}

/// Seconds since 1970 (UTC) of text like "2026-12-27T23:59:00Z" (the
/// seconds, and the `Z`, may be left out; a `+01:00` is taken off).
pub fn parse(text: &str) -> Option<f64> {
    let t = text.trim();
    let (date, time) = t.split_once(['T', ' ']).unwrap_or((t, "00:00:00"));
    let mut d = date.splitn(3, '-').map(|v| v.parse::<i64>().ok());
    let (y, m, dd) = (d.next()??, d.next()??, d.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&dd) {
        return None;
    }
    let (clock, shift) = match time.find(['Z', '+', '-']) {
        Some(i) => {
            let (c, z) = time.split_at(i);
            let shift = if z == "Z" {
                0.0
            } else {
                let sign = if z.starts_with('-') { -1.0 } else { 1.0 };
                let mut hm = z[1..].split(':').map(|v| v.parse::<f64>().ok());
                let (h, mi) = (hm.next()??, hm.next().flatten().unwrap_or(0.0));
                sign * (h * 3600.0 + mi * 60.0)
            };
            (c, shift)
        }
        None => (time, 0.0),
    };
    let mut c = clock.split(':').map(|v| v.parse::<f64>().ok());
    let (h, mi, s) = (c.next()??, c.next().flatten().unwrap_or(0.0), c.next().flatten().unwrap_or(0.0));
    if !(0.0..24.0).contains(&h) || !(0.0..60.0).contains(&mi) || !(0.0..61.0).contains(&s) {
        return None;
    }
    Some(days_of(y, m as u32, dd as u32) as f64 * 86_400.0 + h * 3600.0 + mi * 60.0 + s - shift)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_weeks() {
        let sun = parse("2026-12-27T23:59:00Z").unwrap();
        let d = Date::of(sun);
        assert_eq!((d.year, d.month, d.day, d.hour, d.minute, d.weekday), (2026, 12, 27, 23, 59, 7));
        assert_eq!((d.week, d.week_year), (52, 2026));
        let m = Date::of(sun + 120.0);
        assert_eq!((m.day, m.weekday, m.week, m.week_year), (28, 1, 53, 2026));
        assert_eq!(m.week_start, sun + 60.0);
        assert_eq!(d.week_start + 7.0 * 86_400.0, m.week_start);
        // 2027-01-01 is a Friday in week 53 of 2026.
        let f = Date::of(parse("2027-01-01").unwrap());
        assert_eq!((f.weekday, f.week, f.week_year, f.yearday), (5, 53, 2026, 1));
        assert_eq!(Date::of(0.0).weekday, 4);
        assert_eq!(parse("2026-12-28T00:59:00+01:00"), Some(sun));
        assert_eq!(parse("2026-12-27T18:59:00-05:00"), Some(sun));
        assert_eq!(Date::of(parse("2024-02-29T12:00:00Z").unwrap()).yearday, 60);
        assert!(parse("tomorrow").is_none());
    }
}
