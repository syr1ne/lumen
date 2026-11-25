//! Scheduled AI tasks: a prompt run once, daily, weekly or monthly. Each run
//! writes a report into the task's chat session (an "AI report"), marks it
//! unread, and can send it to notification channels (ntfy, Telegram, e-mail…).

use std::time::Duration;

use chrono::{Datelike, Duration as CDuration, NaiveDate, NaiveTime, TimeZone, Utc};
use lumen_db::mcp::{AiTaskDef, AiTaskInput, TaskSchedule, TaskStatus};
use lumen_types::{Event, MessageStatus, SessionKind, TASK_NAME_MAX, TASK_PROMPT_MAX};

use crate::{Engine, EngineError, EngineResult, notify::Message, sanitize::truncate};

/// How often the scheduler looks for due tasks.
const TICK: Duration = Duration::from_secs(30);

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

/// The next run strictly after `after` (ms), or `None` if there is none.
pub fn next_run(s: &TaskSchedule, tz_offset_min: i32, after: i64) -> Option<i64> {
    let offset = i64::from(tz_offset_min) * 60_000;
    // Work in the user's local time, expressed as a naive UTC timestamp.
    let local_after = Utc
        .timestamp_millis_opt(after + offset)
        .single()?
        .naive_utc();
    let at = |d: NaiveDate, minute: u32| {
        let t = NaiveTime::from_num_seconds_from_midnight_opt(minute.min(1439) * 60, 0)?;
        Some(d.and_time(t).and_utc().timestamp_millis() - offset)
    };
    match *s {
        TaskSchedule::Once { at: t } => (t > after).then_some(t),
        TaskSchedule::Daily { minute } => {
            let today = local_after.date();
            let c = at(today, minute)?;
            if c > after {
                Some(c)
            } else {
                at(today + CDuration::days(1), minute)
            }
        }
        TaskSchedule::Weekly { weekday, minute } => {
            let today = local_after.date();
            let now_wd = today.weekday().num_days_from_monday();
            let ahead = (weekday.min(6) + 7 - now_wd) % 7;
            let c = at(today + CDuration::days(i64::from(ahead)), minute)?;
            if c > after {
                Some(c)
            } else {
                at(today + CDuration::days(i64::from(ahead) + 7), minute)
            }
        }
        TaskSchedule::Monthly { day, minute } => {
            let day = day.clamp(1, 28);
            let today = local_after.date();
            let this = NaiveDate::from_ymd_opt(today.year(), today.month(), day)?;
            let c = at(this, minute)?;
            if c > after {
                return Some(c);
            }
            let (y, m) = if today.month() == 12 {
                (today.year() + 1, 1)
            } else {
                (today.year(), today.month() + 1)
            };
            at(NaiveDate::from_ymd_opt(y, m, day)?, minute)
        }
    }
}

fn validate(t: &AiTaskInput) -> EngineResult<()> {
    if t.name.trim().is_empty() || t.name.chars().count() > TASK_NAME_MAX {
        return Err(invalid(format!(
            "give the task a name of up to {TASK_NAME_MAX} characters"
        )));
    }
    if t.prompt.trim().is_empty() || t.prompt.chars().count() > TASK_PROMPT_MAX {
        return Err(invalid(format!(
            "the prompt must be 1 to {TASK_PROMPT_MAX} characters"
        )));
    }
    match t.schedule {
        TaskSchedule::Daily { minute }
        | TaskSchedule::Weekly { minute, .. }
        | TaskSchedule::Monthly { minute, .. }
            if minute >= 1440 =>
        {
            Err(invalid("the time must be within the day"))
        }
        TaskSchedule::Weekly { weekday, .. } if weekday > 6 => Err(invalid("pick a weekday")),
        TaskSchedule::Monthly { day, .. } if !(1..=28).contains(&day) => {
            Err(invalid("pick a day from 1 to 28"))
        }
        _ => Ok(()),
    }
}

impl Engine {
    pub async fn create_ai_task(&self, uid: i64, t: &AiTaskInput) -> EngineResult<AiTaskDef> {
        validate(t)?;
        let next = next_run(&t.schedule, t.tz_offset_min, lumen_db::now_ms());
        if next.is_none() && !t.paused {
            return Err(invalid("pick a time in the future"));
        }
        let status = if t.paused {
            TaskStatus::Paused
        } else {
            TaskStatus::Scheduled
        };
        let task = self.db().create_ai_task(uid, t, status, next).await?;
        self.emit_to(Some(uid), Event::AiChanged);
        Ok(task)
    }

    pub async fn update_ai_task(
        &self,
        uid: i64,
        id: i64,
        t: &AiTaskInput,
    ) -> EngineResult<AiTaskDef> {
        self.db().owns("ai_tasks", id, uid).await?;
        validate(t)?;
        let next = next_run(&t.schedule, t.tz_offset_min, lumen_db::now_ms());
        let status = match (t.paused, next) {
            (true, _) => TaskStatus::Paused,
            (false, Some(_)) => TaskStatus::Scheduled,
            (false, None) => TaskStatus::Completed,
        };
        let task = self.db().update_ai_task(id, t, status, next).await?;
        self.emit_to(Some(uid), Event::AiChanged);
        Ok(task)
    }

    pub async fn delete_ai_task(&self, uid: i64, id: i64) -> EngineResult<()> {
        self.db().owns("ai_tasks", id, uid).await?;
        self.db().delete_ai_task(id).await?;
        self.emit_to(Some(uid), Event::AiChanged);
        Ok(())
    }

    /// Run a task now (also used by the scheduler). Returns its session id.
    pub async fn run_ai_task(&self, id: i64, scheduled: bool) -> EngineResult<i64> {
        let task = self.db().ai_task(id).await?;
        let uid = self
            .db()
            .owner_of("ai_tasks", id)
            .await?
            .ok_or_else(|| invalid("this task has no owner"))?;
        let session_id = match task.session_id {
            Some(s) if self.db().chat_session(s).await.is_ok() => s,
            _ => {
                self.db()
                    .create_chat_session(uid, &task.name, SessionKind::Task, Some(task.id))
                    .await?
                    .id
            }
        };
        let prompt = format!(
            "This is the scheduled task “{}”, running now. Do what it asks using the tools \
             (look at the user's entries rather than guessing) and write the result as a \
             short, well-structured report.\n\n{}",
            task.name, task.prompt
        );
        let result = self.answer_now(uid, session_id, &prompt).await;
        let (error, report) = match &result {
            Ok(m) if m.status == MessageStatus::Done => (None, Some(m.clone())),
            Ok(m) => (
                Some(
                    m.error
                        .clone()
                        .unwrap_or_else(|| "the run didn't finish".into()),
                ),
                None,
            ),
            Err(e) => (Some(e.to_string()), None),
        };
        let now = lumen_db::now_ms();
        let (next, status) = if !scheduled {
            (task.next_run_at, task.status)
        } else {
            match next_run(&task.schedule, task.tz_offset_min, now) {
                Some(n) => (Some(n), TaskStatus::Scheduled),
                None => (None, TaskStatus::Completed),
            }
        };
        self.db()
            .record_ai_task_run(id, error.as_deref(), next, status, Some(session_id))
            .await?;
        self.emit_to(Some(uid), Event::AiChanged);
        self.emit_to(Some(uid), Event::ChatSessionsChanged);
        if let Some(m) = report
            && !task.channel_ids.is_empty()
        {
            let text: String = m
                .parts
                .iter()
                .filter_map(|p| match p {
                    lumen_types::ChatPart::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            self.send_to_channels(
                uid,
                &task.channel_ids,
                Message {
                    title: format!("AI report: {}", task.name),
                    body: Some(truncate(&text, 20_000)),
                    link: None,
                    app_path: Some(format!("/ai/{session_id}")),
                    tag: format!("lumen-task-{}", task.id),
                },
            )
            .await;
        }
        match error {
            Some(e) if !scheduled => Err(invalid(e)),
            _ => Ok(session_id),
        }
    }

    /// Run due tasks, forever.
    pub async fn run_ai_tasks(self) {
        loop {
            match self.db().due_ai_tasks(lumen_db::now_ms()).await {
                Ok(due) => {
                    for t in due {
                        if let Err(e) = self.run_ai_task(t.id, true).await {
                            tracing::info!(task = %t.name, error = %e, "AI task failed");
                        }
                    }
                }
                Err(e) => tracing::warn!(error = %e, "could not load AI tasks"),
            }
            tokio::time::sleep(TICK).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(s: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(s)
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn schedules() {
        // Wednesday 2026-11-25 10:00 UTC.
        let now = ms("2026-11-25T10:00:00Z");
        assert_eq!(
            next_run(&TaskSchedule::Daily { minute: 9 * 60 }, 0, now),
            Some(ms("2026-11-26T09:00:00Z"))
        );
        assert_eq!(
            next_run(&TaskSchedule::Daily { minute: 18 * 60 }, 0, now),
            Some(ms("2026-11-25T18:00:00Z"))
        );
        // 09:00 in UTC+2 is 07:00 UTC: already past today.
        assert_eq!(
            next_run(&TaskSchedule::Daily { minute: 9 * 60 }, 120, now),
            Some(ms("2026-11-26T07:00:00Z"))
        );
        // Monday 9:00.
        assert_eq!(
            next_run(
                &TaskSchedule::Weekly {
                    weekday: 0,
                    minute: 540
                },
                0,
                now
            ),
            Some(ms("2026-11-30T09:00:00Z"))
        );
        // Wednesday 11:00 is later today.
        assert_eq!(
            next_run(
                &TaskSchedule::Weekly {
                    weekday: 2,
                    minute: 660
                },
                0,
                now
            ),
            Some(ms("2026-11-25T11:00:00Z"))
        );
        assert_eq!(
            next_run(
                &TaskSchedule::Monthly {
                    day: 1,
                    minute: 540
                },
                0,
                now
            ),
            Some(ms("2026-12-01T09:00:00Z"))
        );
        assert_eq!(
            next_run(
                &TaskSchedule::Monthly {
                    day: 1,
                    minute: 540
                },
                0,
                ms("2026-12-15T00:00:00Z")
            ),
            Some(ms("2027-01-01T09:00:00Z"))
        );
        assert_eq!(next_run(&TaskSchedule::Once { at: now - 1 }, 0, now), None);
        assert_eq!(
            next_run(&TaskSchedule::Once { at: now + 5 }, 0, now),
            Some(now + 5)
        );
    }
}
