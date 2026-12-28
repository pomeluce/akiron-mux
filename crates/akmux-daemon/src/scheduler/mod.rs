//! Enhanced Scheduled Tasks Engine (`spec.md` §9.3 / PLAN Step 2.7).
//!
//! Deepening invariants:
//! - Injectable `Clock` trait (`SystemClock` + `FakeClock`) used consistently everywhere.
//! - Supports `OneShot`, `Daily`, `Weekly`, `Monthly`, `Interval`, 5-field `Cron` (up to 4-year
//!   leap-year horizon) and UTC offset timezone parsing (e.g. `UTC`, `+08:00`, `-05:00`, `UTC+8`).
//! - Enforces real `UnattendedPolicy` at the `DriverStartRequest` sandbox/approval seam (not just prompt prose).
//! - `PeriodicRollover` seeds the rolled-over prompt with prior summary AND preserves MCP scope.
//! - Background ticker holds `Weak<DaemonEngine>` and drives idle Chromium reclamation too.

mod dispatch;
mod recurrence;
mod target;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use akmux_protocol::ScheduledTaskId;
use chrono::{DateTime, Duration as ChronoDuration, Utc};

pub use recurrence::{compute_next_cron, compute_next_run_at, compute_next_run_at_tz, evaluate_due, parse_timezone_offset, DueEvaluation};

pub trait Clock: Send + Sync
{
    fn now_utc(&self) -> DateTime<Utc>;
}

#[derive(Default)]
pub struct SystemClock;

impl Clock for SystemClock
{
    fn now_utc(&self) -> DateTime<Utc>
    {
        Utc::now()
    }
}

#[derive(Clone)]
pub struct FakeClock
{
    current: Arc<Mutex<DateTime<Utc>>>,
}

impl FakeClock
{
    pub fn new(start: DateTime<Utc>) -> Self
    {
        Self {
            current: Arc::new(Mutex::new(start)),
        }
    }

    pub fn from_rfc3339(ts: &str) -> Self
    {
        let dt = DateTime::parse_from_rfc3339(ts).expect("valid RFC3339 test timestamp").with_timezone(&Utc);
        Self::new(dt)
    }

    pub fn advance(&self, delta: ChronoDuration)
    {
        if let Ok(mut guard) = self.current.lock() {
            *guard += delta;
        }
    }

    pub fn advance_secs(&self, secs: i64)
    {
        self.advance(ChronoDuration::seconds(secs));
    }

    pub fn set(&self, dt: DateTime<Utc>)
    {
        if let Ok(mut guard) = self.current.lock() {
            *guard = dt;
        }
    }
}

impl Clock for FakeClock
{
    fn now_utc(&self) -> DateTime<Utc>
    {
        *self.current.lock().unwrap()
    }
}

#[derive(Default)]
pub struct SchedulerRuntime
{
    pub(crate) active_tasks: HashSet<ScheduledTaskId>,
    pub(crate) queued_followups: HashMap<ScheduledTaskId, bool>,
}
