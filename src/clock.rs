//! The wall clock, with an offset so demo mode can pretend it's 10:18, and how times read.

use std::sync::atomic::{AtomicI64, Ordering};

use chrono::{DateTime, Duration, Local, NaiveTime, TimeZone, Timelike};

/// Milliseconds added to the real time: zero unless `--demo` set a pretend time.
static OFFSET_MS: AtomicI64 = AtomicI64::new(0);

pub type Time = DateTime<Local>;

/// Now, as Cue sees it.
pub fn now() -> Time {
    Local::now() + Duration::milliseconds(OFFSET_MS.load(Ordering::Relaxed))
}

/// Moves the clock so it reads `hh:mm[:ss]` today. Returns false for a time it can't read.
pub fn set_demo(time: &str) -> bool {
    let parts: Vec<u32> = time.split(':').filter_map(|p| p.parse().ok()).collect();
    if parts.len() < 2 || parts.len() != time.split(':').count() {
        return false;
    }
    let Some(at) = NaiveTime::from_hms_opt(parts[0], parts[1], parts.get(2).copied().unwrap_or(0)) else { return false };
    let real = Local::now();
    let Some(target) = Local.from_local_datetime(&real.date_naive().and_time(at)).earliest() else { return false };
    OFFSET_MS.store((target - real).num_milliseconds(), Ordering::Relaxed);
    true
}

/// Midnight at the start of `t`'s day.
pub fn start_of_day(t: Time) -> Time {
    let day = t.date_naive().and_hms_opt(0, 0, 0).expect("midnight exists");
    Local.from_local_datetime(&day).earliest().unwrap_or(t)
}

/// `t` shifted by whole days, at the same wall-clock time.
pub fn add_days(t: Time, days: i64) -> Time {
    let shifted = t.naive_local() + Duration::days(days);
    Local.from_local_datetime(&shifted).earliest().unwrap_or(t + Duration::days(days))
}

pub fn same_day(a: Time, b: Time) -> bool {
    a.date_naive() == b.date_naive()
}

/// Hours since `t`'s midnight: 10:30 is 10.5.
pub fn hours(t: Time) -> f32 {
    t.hour() as f32 + t.minute() as f32 / 60.0 + t.second() as f32 / 3600.0
}

/// "9:00 AM".
pub fn time(t: Time) -> String {
    let h = t.hour();
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    format!("{h12}:{:02} {}", t.minute(), if h < 12 { "AM" } else { "PM" })
}

/// "10:30 AM – 10:45 AM".
pub fn range(a: Time, b: Time) -> String {
    format!("{} – {}", time(a), time(b))
}

/// "10:30 – 10:45 AM": the half of the day said once when both ends share it.
pub fn range_short(a: Time, b: Time) -> String {
    if (a.hour() < 12) == (b.hour() < 12) {
        let full = time(a);
        format!("{} – {}", full.trim_end_matches(" AM").trim_end_matches(" PM"), time(b))
    } else {
        range(a, b)
    }
}

/// Whole minutes in `secs`, rounded up: 61 seconds is 2 minutes.
pub fn minutes(secs: f64) -> i64 {
    (secs / 60.0).ceil().max(0.0) as i64
}

/// "0:42", "12:05".
pub fn countdown(secs: f64) -> String {
    let t = secs.ceil().max(0.0) as i64;
    format!("{}:{:02}", t / 60, t % 60)
}

/// Seconds from `a` to `b`.
pub fn secs(a: Time, b: Time) -> f64 {
    (b - a).num_milliseconds() as f64 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> Time {
        Local.from_local_datetime(&chrono::NaiveDate::from_ymd_opt(2026, 3, 4).unwrap().and_hms_opt(h, m, 0).unwrap()).unwrap()
    }

    #[test]
    fn times_read_like_the_design() {
        assert_eq!(time(at(9, 0)), "9:00 AM");
        assert_eq!(time(at(0, 5)), "12:05 AM");
        assert_eq!(time(at(13, 30)), "1:30 PM");
        assert_eq!(range(at(10, 30), at(10, 45)), "10:30 AM – 10:45 AM");
        assert_eq!(range_short(at(10, 30), at(10, 45)), "10:30 – 10:45 AM");
        assert_eq!(range_short(at(11, 30), at(12, 15)), "11:30 AM – 12:15 PM");
        assert_eq!(countdown(42.0), "0:42");
        assert_eq!(countdown(41.2), "0:42");
        assert_eq!(minutes(61.0), 2);
        assert_eq!(minutes(-5.0), 0);
    }

    #[test]
    fn demo_time_needs_hours_and_minutes() {
        assert!(!set_demo("10"));
        assert!(!set_demo("ten:18"));
        assert!(set_demo("10:18:30"));
        let n = now();
        assert_eq!((n.hour(), n.minute()), (10, 18));
        OFFSET_MS.store(0, Ordering::Relaxed);
    }
}
