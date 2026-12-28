use std::collections::HashSet;

use akmux_protocol::*;
use chrono::{DateTime, Datelike, Duration as ChronoDuration, FixedOffset, TimeZone, Timelike, Utc};

/// Parses a timezone spec (`"UTC"`, `""`, `"+08:00"`, `"-05:00"`, `"UTC+8"`, `"Asia/Shanghai"`, etc.)
/// into a `FixedOffset` (falling back cleanly to UTC if unknown).
pub fn parse_timezone_offset(tz: &str) -> FixedOffset
{
    let t = tz.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("utc") || t.eq_ignore_ascii_case("z") {
        return FixedOffset::east_opt(0).unwrap();
    }
    // Common IANA aliases without adding heavy tzdb binaries
    match t {
        "Asia/Shanghai" | "Asia/Hong_Kong" | "Asia/Singapore" | "Asia/Taipei" => return FixedOffset::east_opt(8 * 3600).unwrap(),
        "Asia/Tokyo" | "Asia/Seoul" => return FixedOffset::east_opt(9 * 3600).unwrap(),
        "Europe/London" => return FixedOffset::east_opt(0).unwrap(),
        "Europe/Berlin" | "Europe/Paris" => return FixedOffset::east_opt(3600).unwrap(),
        "America/New_York" => return FixedOffset::west_opt(5 * 3600).unwrap(),
        "America/Los_Angeles" => return FixedOffset::west_opt(8 * 3600).unwrap(),
        _ => {}
    }
    let stripped = t.strip_prefix("UTC").or_else(|| t.strip_prefix("utc")).unwrap_or(t).trim();
    if let Some(sign) = stripped.chars().next().filter(|&c| c == '+' || c == '-') {
        let rest = &stripped[1..];
        let (h, m) = match rest.split_once(':') {
            Some((hs, ms)) => (hs.parse::<i32>().ok(), ms.parse::<i32>().ok()),
            None => (rest.parse::<i32>().ok(), Some(0)),
        };
        if let (Some(hours), Some(mins)) = (h, m) {
            let total = hours * 3600 + mins * 60;
            if total <= 14 * 3600 {
                return if sign == '+' {
                    FixedOffset::east_opt(total).unwrap_or_else(|| FixedOffset::east_opt(0).unwrap())
                } else {
                    FixedOffset::west_opt(total).unwrap_or_else(|| FixedOffset::east_opt(0).unwrap())
                };
            }
        }
    }
    FixedOffset::east_opt(0).unwrap()
}

pub fn compute_next_run_at(recurrence: &ScheduleRecurrence, after: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, String>
{
    compute_next_run_at_tz(recurrence, after, "UTC")
}

/// Evaluates the next scheduled firing instant strictly AFTER `after` in the task's configured timezone.
pub fn compute_next_run_at_tz(recurrence: &ScheduleRecurrence, after: DateTime<Utc>, timezone: &str) -> Result<Option<DateTime<Utc>>, String>
{
    let offset = parse_timezone_offset(timezone);
    let local_after = after.with_timezone(&offset);

    match recurrence {
        ScheduleRecurrence::OneShot { run_at } => {
            let dt = DateTime::parse_from_rfc3339(run_at)
                .map_err(|e| format!("invalid one_shot timestamp `{run_at}`: {e}"))?
                .with_timezone(&Utc);
            if dt > after {
                Ok(Some(dt))
            } else {
                Ok(None)
            }
        }
        ScheduleRecurrence::Interval { every_seconds } => {
            if *every_seconds == 0 {
                return Err("interval every_seconds must be > 0".into());
            }
            Ok(Some(after + ChronoDuration::seconds(*every_seconds as i64)))
        }
        ScheduleRecurrence::Daily { hour, minute } => {
            if *hour > 23 || *minute > 59 {
                return Err("invalid daily hour/minute".into());
            }
            let today = offset
                .with_ymd_and_hms(local_after.year(), local_after.month(), local_after.day(), u32::from(*hour), u32::from(*minute), 0)
                .single()
                .ok_or_else(|| "cannot construct daily date".to_owned())?;
            let next_local = if today > local_after { today } else { today + ChronoDuration::days(1) };
            Ok(Some(next_local.with_timezone(&Utc)))
        }
        ScheduleRecurrence::Weekly { weekdays, hour, minute } => {
            if weekdays.is_empty() || weekdays.iter().any(|&w| w == 0 || w > 7) || *hour > 23 || *minute > 59 {
                return Err("invalid weekly schedule (weekdays must be 1..=7)".into());
            }
            for day_offset in 0..=7 {
                let d = local_after + ChronoDuration::days(day_offset);
                let iso_dow = d.weekday().number_from_monday() as u8;
                if weekdays.contains(&iso_dow) {
                    let candidate = offset
                        .with_ymd_and_hms(d.year(), d.month(), d.day(), u32::from(*hour), u32::from(*minute), 0)
                        .single()
                        .ok_or_else(|| "cannot construct weekly date".to_owned())?;
                    if candidate > local_after {
                        return Ok(Some(candidate.with_timezone(&Utc)));
                    }
                }
            }
            Ok(None)
        }
        ScheduleRecurrence::Monthly { day_of_month, hour, minute } => {
            if *day_of_month == 0 || *day_of_month > 31 || *hour > 23 || *minute > 59 {
                return Err("invalid monthly schedule".into());
            }
            let mut year = local_after.year();
            let mut month = local_after.month();
            for _ in 0..24 {
                let max_day = days_in_month(year, month);
                let clamped = u32::from(*day_of_month).min(max_day);
                if let Some(candidate) = offset.with_ymd_and_hms(year, month, clamped, u32::from(*hour), u32::from(*minute), 0).single() {
                    if candidate > local_after {
                        return Ok(Some(candidate.with_timezone(&Utc)));
                    }
                }
                if month == 12 {
                    year += 1;
                    month = 1;
                } else {
                    month += 1;
                }
            }
            Ok(None)
        }
        ScheduleRecurrence::Cron { expression } => compute_next_cron_tz(expression, after, offset),
    }
}

pub fn compute_next_cron(expression: &str, after: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, String>
{
    compute_next_cron_tz(expression, after, FixedOffset::east_opt(0).unwrap())
}

fn compute_next_cron_tz(expression: &str, after: DateTime<Utc>, offset: FixedOffset) -> Result<Option<DateTime<Utc>>, String>
{
    let fields: Vec<&str> = expression.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!("cron expression must have exactly 5 fields, got {}", fields.len()));
    }
    let minutes = parse_cron_field(fields[0], 0, 59)?;
    let hours = parse_cron_field(fields[1], 0, 23)?;
    let doms = parse_cron_field(fields[2], 1, 31)?;
    let months = parse_cron_field(fields[3], 1, 12)?;
    let dows = parse_cron_field(fields[4], 0, 7)?;

    let local_after = after.with_timezone(&offset);
    let mut cursor = offset
        .with_ymd_and_hms(local_after.year(), local_after.month(), local_after.day(), local_after.hour(), local_after.minute(), 0)
        .single()
        .ok_or_else(|| "cannot align cron cursor".to_owned())?
        + ChronoDuration::minutes(1);

    // 4-year horizon covers leap-day (Feb 29) schedules cleanly
    let limit = local_after + ChronoDuration::days(366 * 4);
    while cursor <= limit {
        if !months.contains(&(cursor.month() as u8)) {
            let (ny, nm) = if cursor.month() == 12 {
                (cursor.year() + 1, 1)
            } else {
                (cursor.year(), cursor.month() + 1)
            };
            cursor = offset.with_ymd_and_hms(ny, nm, 1, 0, 0, 0).single().unwrap();
            continue;
        }
        let dow_sun0 = cursor.weekday().num_days_from_sunday() as u8;
        let dow_mon1 = cursor.weekday().number_from_monday() as u8;
        let dow_ok = dows.contains(&dow_sun0) || (dow_sun0 == 0 && dows.contains(&7)) || (dow_mon1 == 7 && dows.contains(&7));
        if !doms.contains(&(cursor.day() as u8)) || !dow_ok {
            let next_day = cursor.date_naive() + ChronoDuration::days(1);
            cursor = offset.from_local_datetime(&next_day.and_hms_opt(0, 0, 0).unwrap()).single().unwrap();
            continue;
        }
        if !hours.contains(&(cursor.hour() as u8)) {
            cursor += ChronoDuration::hours(1);
            cursor = cursor.with_minute(0).unwrap();
            continue;
        }
        if minutes.contains(&(cursor.minute() as u8)) {
            return Ok(Some(cursor.with_timezone(&Utc)));
        }
        cursor += ChronoDuration::minutes(1);
    }
    Ok(None)
}

fn parse_cron_field(spec: &str, min: u8, max: u8) -> Result<HashSet<u8>, String>
{
    let mut set = HashSet::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(format!("empty cron token in `{spec}`"));
        }
        let (range_part, step) = match part.split_once('/') {
            Some((lhs, rhs)) => {
                let s = rhs.parse::<u8>().map_err(|_| format!("invalid cron step `{rhs}`"))?;
                if s == 0 {
                    return Err("cron step must be > 0".into());
                }
                (lhs, s)
            }
            None => (part, 1),
        };
        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let sa = a.parse::<u8>().map_err(|_| format!("invalid cron value `{a}`"))?;
            let eb = b.parse::<u8>().map_err(|_| format!("invalid cron value `{b}`"))?;
            if sa < min || eb > max || sa > eb {
                return Err(format!("cron range `{range_part}` out of bounds {min}..={max}"));
            }
            (sa, eb)
        } else {
            let v = range_part.parse::<u8>().map_err(|_| format!("invalid cron value `{range_part}`"))?;
            if v < min || v > max {
                return Err(format!("cron value `{v}` out of bounds {min}..={max}"));
            }
            if step > 1 {
                (v, max)
            } else {
                (v, v)
            }
        };
        let mut cur = start;
        while cur <= end {
            set.insert(cur);
            match cur.checked_add(step) {
                Some(next) => cur = next,
                None => break,
            }
        }
    }
    Ok(set)
}

fn days_in_month(year: i32, month: u32) -> u32
{
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    let first_next = chrono::NaiveDate::from_ymd_opt(ny, nm, 1).unwrap();
    first_next.pred_opt().unwrap().day()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DueEvaluation
{
    NotDue,
    InitializeNext
    {
        next_at: Option<DateTime<Utc>>,
    },
    FireNow
    {
        next_after: Option<DateTime<Utc>>,
    },
    SkipMissed
    {
        next_after: Option<DateTime<Utc>>,
    },
    Expired,
}

pub fn evaluate_due(task: &ScheduledTask, now: DateTime<Utc>) -> Result<DueEvaluation, String>
{
    if !task.enabled {
        return Ok(DueEvaluation::NotDue);
    }
    if let Some(start_str) = &task.start_at {
        if let Ok(start) = DateTime::parse_from_rfc3339(start_str) {
            if now < start.with_timezone(&Utc) {
                return Ok(DueEvaluation::NotDue);
            }
        }
    }
    if let Some(end_str) = &task.end_at {
        if let Ok(end) = DateTime::parse_from_rfc3339(end_str) {
            if now > end.with_timezone(&Utc) {
                return Ok(DueEvaluation::Expired);
            }
        }
    }

    let Some(next_str) = &task.next_run_at else {
        let computed = compute_next_run_at_tz(&task.recurrence, now, &task.timezone)?;
        return Ok(DueEvaluation::InitializeNext { next_at: computed });
    };

    let scheduled_for = DateTime::parse_from_rfc3339(next_str)
        .map_err(|e| format!("invalid next_run_at `{next_str}`: {e}"))?
        .with_timezone(&Utc);

    if scheduled_for > now {
        return Ok(DueEvaluation::NotDue);
    }

    let next_future = if task.repeat_enabled && !matches!(task.recurrence, ScheduleRecurrence::OneShot { .. }) {
        compute_next_run_at_tz(&task.recurrence, now, &task.timezone)?
    } else {
        None
    };

    let overdue_secs = (now - scheduled_for).num_seconds();
    if overdue_secs > 60 && task.missed_run == MissedRunPolicy::Skip {
        return Ok(DueEvaluation::SkipMissed { next_after: next_future });
    }

    Ok(DueEvaluation::FireNow { next_after: next_future })
}
