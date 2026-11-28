//! Khoảng ngày và nhóm kỳ của báo cáo (T1, T5).
//!
//! Ngày `from` / `to` là ngày **giờ máy chính**. Ranh giới được đổi sang UTC trong Rust (cùng
//! định dạng `created_at`, so sánh chuỗi được, dùng được chỉ mục), còn khoá kỳ tính bằng
//! `date(created_at, '+N minutes')` với `N` là độ lệch giờ của [`ReportClock`].

use chrono::{Datelike, Duration, Local, NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::inventory::ledger::valid_date;

/// Khoảng dài nhất (số ngày, gồm cả hai đầu): 3 năm.
pub const MAX_RANGE_DAYS: i64 = 1_096;
/// Nhóm theo ngày chỉ cho khoảng tới từng này ngày.
pub const MAX_DAY_GROUP_DAYS: i64 = 186;

/// Độ lệch giờ máy chính và "hôm nay" dùng cho báo cáo. Test dựng cố định
/// (`ReportClock::fixed(420, …)`) để kết quả không phụ thuộc múi giờ máy chạy test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportClock {
    /// Giờ máy − UTC, phút (Việt Nam: 420).
    pub offset_minutes: i32,
    pub today: NaiveDate,
}

impl ReportClock {
    /// Độ lệch và ngày hiện tại của `chrono::Local::now()`.
    pub fn local_now() -> ReportClock {
        let now = Local::now();
        ReportClock {
            offset_minutes: now.offset().local_minus_utc() / 60,
            today: now.date_naive(),
        }
    }

    pub fn fixed(offset_minutes: i32, today: NaiveDate) -> ReportClock {
        ReportClock {
            offset_minutes,
            today,
        }
    }

    /// Modifier SQLite đổi UTC sang giờ máy, vd. `+420 minutes`.
    pub(crate) fn modifier(&self) -> String {
        format!("{:+} minutes", self.offset_minutes)
    }

    /// Nửa đêm giờ máy của `d`, đổi sang UTC ISO mili-giây (`…Z`).
    pub(crate) fn midnight_utc(&self, d: NaiveDate) -> String {
        let local = d.and_time(NaiveTime::MIN);
        let utc = local - Duration::minutes(i64::from(self.offset_minutes));
        utc.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
    }
}

/// Khoảng ngày giờ máy, gồm cả hai đầu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateRange {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

fn parse_day(field: &str, raw: Option<&str>, today: NaiveDate) -> Result<NaiveDate, CoreError> {
    let raw = raw.map(str::trim).filter(|s| !s.is_empty());
    let Some(s) = raw else {
        return Ok(today);
    };
    let bad = || CoreError::validation(field, "ngày phải có dạng YYYY-MM-DD");
    if !valid_date(s) {
        return Err(bad());
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| bad())
}

impl DateRange {
    /// `from` / `to` dạng `YYYY-MM-DD`; thiếu (hoặc rỗng) thì là hôm nay. Sai định dạng → field
    /// `from` / `to`; `from > to` hoặc dài hơn [`MAX_RANGE_DAYS`] ngày → field `to`.
    pub fn parse(
        from: Option<&str>,
        to: Option<&str>,
        clock: &ReportClock,
    ) -> Result<DateRange, CoreError> {
        let from = parse_day("from", from, clock.today)?;
        let to = parse_day("to", to, clock.today)?;
        let r = DateRange { from, to };
        if from > to {
            return Err(CoreError::validation(
                "to",
                "ngày kết thúc trước ngày bắt đầu",
            ));
        }
        if r.days() > MAX_RANGE_DAYS {
            return Err(CoreError::validation("to", "tối đa 3 năm"));
        }
        Ok(r)
    }

    /// Số ngày, gồm cả hai đầu.
    pub fn days(&self) -> i64 {
        (self.to - self.from).num_days() + 1
    }
}

/// `[from 00:00 giờ máy, to+1 00:00 giờ máy)` đổi sang UTC ISO mili-giây.
pub fn bounds(r: &DateRange, clock: &ReportClock) -> (String, String) {
    (
        clock.midnight_utc(r.from),
        clock.midnight_utc(r.to + Duration::days(1)),
    )
}

/// Nhóm kỳ của báo cáo theo thời gian.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Day,
    /// Tuần bắt đầu thứ Hai.
    Week,
    Month,
}

impl Group {
    pub fn as_str(&self) -> &'static str {
        match self {
            Group::Day => "day",
            Group::Week => "week",
            Group::Month => "month",
        }
    }

    /// `day` / `week` / `month`; khác thì lỗi field `group`.
    pub fn parse(s: &str) -> Result<Group, CoreError> {
        match s.trim() {
            "day" => Ok(Group::Day),
            "week" => Ok(Group::Week),
            "month" => Ok(Group::Month),
            _ => Err(CoreError::validation(
                "group",
                "nhóm theo ngày (day), tuần (week) hoặc tháng (month)",
            )),
        }
    }

    /// Nhóm theo ngày chỉ cho khoảng tới [`MAX_DAY_GROUP_DAYS`] ngày (field `group`).
    pub fn check(&self, r: &DateRange) -> Result<(), CoreError> {
        if *self == Group::Day && r.days() > MAX_DAY_GROUP_DAYS {
            return Err(CoreError::validation(
                "group",
                "khoảng dài, hãy nhóm theo tuần hoặc tháng",
            ));
        }
        Ok(())
    }
}

/// Biểu thức SQL khoá kỳ trên cột thời gian `col` (UTC ISO), theo giờ máy của `clock`:
/// ngày `YYYY-MM-DD`, tuần là ngày thứ Hai đầu tuần, tháng `YYYY-MM`.
pub(crate) fn period_sql(group: Group, clock: &ReportClock, col: &str) -> String {
    let m = clock.modifier();
    match group {
        Group::Day => format!("date({col}, '{m}')"),
        Group::Week => format!("date({col}, '{m}', 'weekday 0', '-6 days')"),
        Group::Month => format!("strftime('%Y-%m', {col}, '{m}')"),
    }
}

/// Một kỳ của báo cáo; kỳ tuần / tháng bị cắt theo `from` / `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Period {
    /// Khoá kỳ như [`period_sql`]: `2026-11-03`, tuần `2026-11-02` (thứ Hai), tháng `2026-11`.
    pub key: String,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

fn month_start(d: NaiveDate) -> NaiveDate {
    d.with_day(1).expect("ngày 1 luôn hợp lệ")
}

fn next_month(d: NaiveDate) -> NaiveDate {
    let first = month_start(d);
    if first.month() == 12 {
        NaiveDate::from_ymd_opt(first.year() + 1, 1, 1).expect("tháng 1")
    } else {
        NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1).expect("tháng sau")
    }
}

/// Đủ các kỳ trong khoảng, theo thứ tự thời gian (kỳ trống vẫn có).
pub(crate) fn periods(r: &DateRange, group: Group) -> Vec<Period> {
    let mut out = Vec::new();
    let mut d = r.from;
    while d <= r.to {
        let (key, start, next) = match group {
            Group::Day => (d.format("%Y-%m-%d").to_string(), d, d + Duration::days(1)),
            Group::Week => {
                let monday = d - Duration::days(i64::from(d.weekday().num_days_from_monday()));
                (
                    monday.format("%Y-%m-%d").to_string(),
                    monday,
                    monday + Duration::days(7),
                )
            }
            Group::Month => {
                let first = month_start(d);
                (first.format("%Y-%m").to_string(), first, next_month(d))
            }
        };
        out.push(Period {
            key,
            start: start.max(r.from),
            end: (next - Duration::days(1)).min(r.to),
        });
        d = next;
    }
    out
}
