use akmux_protocol::*;
use chrono::{Datelike, TimeZone, Timelike, Utc};

use super::*;

#[test]
fn recurrence_computes_oneshot_daily_weekly_monthly_interval_timezone_and_5field_cron()
{
    let base = Utc.with_ymd_and_hms(2026, 1, 31, 10, 0, 0).unwrap();

    let one = compute_next_run_at(
        &ScheduleRecurrence::OneShot {
            run_at: "2026-01-31T12:00:00Z".into(),
        },
        base,
    )
    .unwrap()
    .unwrap();
    assert_eq!(one.hour(), 12);
    assert!(compute_next_run_at(
        &ScheduleRecurrence::OneShot {
            run_at: "2026-01-31T09:00:00Z".into()
        },
        base
    )
    .unwrap()
    .is_none());

    // Timezone aware Daily: 18:00 Asia/Shanghai (+08:00) == 10:00 UTC (already at 10:00 UTC -> next day 10:00 UTC!)
    let daily_sh = compute_next_run_at_tz(&ScheduleRecurrence::Daily { hour: 18, minute: 0 }, base, "Asia/Shanghai")
        .unwrap()
        .unwrap();
    assert_eq!((daily_sh.month(), daily_sh.day(), daily_sh.hour()), (2, 1, 10));

    // Monthly day 31 clamps cleanly to Feb 28 in non-leap year 2026
    let monthly = compute_next_run_at(
        &ScheduleRecurrence::Monthly {
            day_of_month: 31,
            hour: 9,
            minute: 0,
        },
        base,
    )
    .unwrap()
    .unwrap();
    assert_eq!((monthly.month(), monthly.day(), monthly.hour()), (2, 28, 9));

    // Weekly rejects invalid weekday 0 or 8
    assert!(compute_next_run_at(
        &ScheduleRecurrence::Weekly {
            weekdays: vec![0],
            hour: 9,
            minute: 0
        },
        base
    )
    .is_err());

    // Interval
    let interval = compute_next_run_at(&ScheduleRecurrence::Interval { every_seconds: 900 }, base).unwrap().unwrap();
    assert_eq!((interval - base).num_seconds(), 900);

    // 5-field Cron: every 15 minutes on Mon-Fri at 9-17
    let cron_next = compute_next_run_at(
        &ScheduleRecurrence::Cron {
            expression: "*/15 9-17 * * 1-5".into(),
        },
        base,
    )
    .unwrap()
    .unwrap();
    assert_eq!((cron_next.month(), cron_next.day(), cron_next.hour(), cron_next.minute()), (2, 2, 9, 0));
}

#[test]
fn missed_run_policy_skips_or_fires_at_most_once_on_wake()
{
    let mut task = ScheduledTask {
        id: "task-1".into(),
        title: "Daily summary".into(),
        prompt_or_goal: "Summarize work".into(),
        agent: AgentKind::Codex,
        model: None,
        reasoning_effort: None,
        recurrence: ScheduleRecurrence::Daily { hour: 18, minute: 0 },
        repeat_enabled: true,
        timezone: "UTC".into(),
        start_at: None,
        end_at: None,
        enabled: true,
        paused_reason: None,
        target: ScheduleExecutionTarget::FreshRun {
            project_id: None,
            group_id: None,
            use_isolated_worktree: false,
        },
        concurrency: ConcurrencyPolicy::Skip,
        missed_run: MissedRunPolicy::RunOnceOnWake,
        unattended: UnattendedPolicy::ReadOnly,
        notification_policy: ScheduleNotificationPolicy::Important,
        max_duration_secs: 600,
        workspace_inspection: WorkspaceInspectionScope::default(),
        enable_browser_mcp: false,
        next_run_at: Some("2026-01-01T18:00:00Z".into()),
        last_run_at: None,
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
    };

    let wake_now = Utc.with_ymd_and_hms(2026, 1, 6, 19, 0, 0).unwrap();
    match evaluate_due(&task, wake_now).unwrap() {
        DueEvaluation::FireNow { next_after } => {
            let next = next_after.unwrap();
            assert_eq!((next.day(), next.hour()), (7, 18));
        }
        other => panic!("expected FireNow, got {other:?}"),
    }

    task.missed_run = MissedRunPolicy::Skip;
    match evaluate_due(&task, wake_now).unwrap() {
        DueEvaluation::SkipMissed { next_after } => {
            let next = next_after.unwrap();
            assert_eq!((next.day(), next.hour()), (7, 18));
        }
        other => panic!("expected SkipMissed, got {other:?}"),
    }
}
