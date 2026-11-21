use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, PgConnection, PgPool, types::Json};
use uuid::Uuid;

use crate::{
    error::{Error, Result},
    learning::{self, NewEvent},
    private_logs,
};

pub const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
pub const ORDINALS: [&str; 6] = ["First", "Second", "Third", "Fourth", "Fifth", "Last"];

#[derive(Clone, Copy, Deserialize, Serialize, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Pattern {
    Daily,
    Weekly { weekdays: u8 },
    MonthlyDay { day: u32 },
    MonthlyWeekday { ordinal: u32, weekday: u32 },
}

impl Pattern {
    pub fn key(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly { .. } => "weekly",
            Self::MonthlyDay { .. } => "monthly_day",
            Self::MonthlyWeekday { .. } => "monthly_weekday",
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct Recurrence {
    pub interval: u32,
    #[serde(flatten)]
    pub pattern: Pattern,
}

impl Recurrence {
    fn next_on_or_after(self, start: NaiveDate, earliest: NaiveDate) -> Option<NaiveDate> {
        let earliest = start.max(earliest);
        let interval = i64::from(self.interval);
        let elapsed = earliest.signed_duration_since(start).num_days();
        let next = match self.pattern {
            Pattern::Daily => {
                earliest.checked_add_days(Days::new(((-elapsed).rem_euclid(interval)) as u64))
            }
            Pattern::Weekly { weekdays } => {
                let first_weekday = i64::from(start.weekday().num_days_from_monday());
                (0..interval * 7).find_map(|delta| {
                    let day_in_calendar = elapsed + first_weekday + delta;
                    let week = day_in_calendar / 7;
                    (week % interval == 0 && weekdays & (1 << (day_in_calendar % 7)) != 0)
                        .then(|| earliest.checked_add_days(Days::new(delta as u64)))
                        .flatten()
                })
            }
            pattern => {
                let month_index =
                    |date: NaiveDate| i64::from(date.year()) * 12 + i64::from(date.month0());
                let earliest_month = month_index(earliest);
                let elapsed_months = earliest_month - month_index(start);
                let first_month = earliest_month + (-elapsed_months).rem_euclid(interval);
                // Gregorian dates and weekdays repeat every 400 years.
                (first_month..=(9999 * 12 + 11))
                    .step_by(self.interval as usize)
                    .take(4800)
                    .find_map(|month| {
                        let year = (month / 12) as i32;
                        let month = (month % 12 + 1) as u32;
                        let first = NaiveDate::from_ymd_opt(year, month, 1)?;
                        let day = match pattern {
                            Pattern::MonthlyDay { day } => day,
                            Pattern::MonthlyWeekday {
                                ordinal: 5,
                                weekday,
                            } => {
                                let last = first
                                    .checked_add_months(chrono::Months::new(1))?
                                    .pred_opt()?;
                                let offset =
                                    (7 + last.weekday().num_days_from_monday() - weekday) % 7;
                                last.day() - offset
                            }
                            Pattern::MonthlyWeekday { ordinal, weekday } => {
                                let offset =
                                    (7 + weekday - first.weekday().num_days_from_monday()) % 7;
                                1 + offset + ordinal * 7
                            }
                            _ => unreachable!("monthly pattern"),
                        };
                        NaiveDate::from_ymd_opt(year, month, day).filter(|date| *date >= earliest)
                    })
            }
        };
        next.filter(|date| date.year() <= 9999)
    }

    pub fn description(self) -> String {
        let unit = match self.pattern {
            Pattern::Daily => "day",
            Pattern::Weekly { .. } => "week",
            _ => "month",
        };
        let cadence = if self.interval == 1 {
            format!("Every {unit}")
        } else {
            format!("Every {} {unit}s", self.interval)
        };
        match self.pattern {
            Pattern::Daily => cadence,
            Pattern::Weekly { weekdays } => {
                let names = WEEKDAYS
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, day)| (weekdays & (1 << i) != 0).then_some(day))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{cadence} on {names}")
            }
            Pattern::MonthlyDay { day } => format!("{cadence} on day {day}"),
            Pattern::MonthlyWeekday { ordinal, weekday } => {
                let ordinal = ORDINALS[ordinal as usize].to_ascii_lowercase();
                format!("{cadence} on the {ordinal} {}", WEEKDAYS[weekday as usize])
            }
        }
    }
}

#[derive(FromRow, Serialize)]
pub struct Schedule {
    pub id: Uuid,
    pub metric: String,
    pub amount: Decimal,
    pub language: String,
    pub note: String,
    pub start_date: NaiveDate,
    pub local_time: NaiveTime,
    pub timezone: String,
    pub recurrence: Json<Recurrence>,
    pub last_date: Option<NaiveDate>,
    pub next_date: NaiveDate,
    pub next_run: DateTime<Utc>,
    pub enabled: bool,
}

#[derive(Deserialize)]
pub struct Form {
    pub request_id: Uuid,
    pub metric: String,
    pub amount: String,
    pub language: String,
    pub note: String,
    pub start_date: String,
    pub local_time: String,
    pub timezone: String,
    pub interval: u32,
    pub pattern: String,
    pub month_day: Option<u32>,
    pub ordinal: Option<u32>,
    pub weekday: Option<u32>,
    pub mon: Option<bool>,
    pub tue: Option<bool>,
    pub wed: Option<bool>,
    pub thu: Option<bool>,
    pub fri: Option<bool>,
    pub sat: Option<bool>,
    pub sun: Option<bool>,
}

impl Form {
    fn recurrence(&self) -> Result<Recurrence> {
        if !(1..=12).contains(&self.interval) {
            return Err(Error::bad("Repeat every 1 to 12 days, weeks, or months"));
        }
        let pattern = match self.pattern.as_str() {
            "daily" => Pattern::Daily,
            "weekly" => {
                let flags = [
                    self.mon, self.tue, self.wed, self.thu, self.fri, self.sat, self.sun,
                ];
                let weekdays = flags.into_iter().enumerate().fold(0, |mask, (i, day)| {
                    mask | (u8::from(day.unwrap_or(false)) << i)
                });
                if weekdays == 0 {
                    return Err(Error::bad(
                        "Choose at least one weekday for a weekly schedule",
                    ));
                }
                Pattern::Weekly { weekdays }
            }
            "monthly_day" => {
                let day = self
                    .month_day
                    .filter(|day| (1..=31).contains(day))
                    .ok_or_else(|| Error::bad("Choose a day from 1 to 31"))?;
                Pattern::MonthlyDay { day }
            }
            "monthly_weekday" => {
                let ordinal = self
                    .ordinal
                    .filter(|value| *value <= 5)
                    .ok_or_else(|| Error::bad("Choose which week of the month to use"))?;
                let weekday = self
                    .weekday
                    .filter(|value| *value <= 6)
                    .ok_or_else(|| Error::bad("Choose a weekday"))?;
                Pattern::MonthlyWeekday { ordinal, weekday }
            }
            _ => return Err(Error::bad("Choose a repetition pattern")),
        };
        Ok(Recurrence {
            interval: self.interval,
            pattern,
        })
    }
}

async fn local_date(conn: &mut PgConnection, now: DateTime<Utc>, zone: &str) -> Result<NaiveDate> {
    Ok(
        sqlx::query_scalar("SELECT ($1::timestamptz AT TIME ZONE $2)::date")
            .bind(now)
            .bind(zone)
            .fetch_one(conn)
            .await?,
    )
}

async fn utc_at(
    conn: &mut PgConnection,
    date: NaiveDate,
    time: NaiveTime,
    zone: &str,
) -> Result<DateTime<Utc>> {
    Ok(sqlx::query_scalar("SELECT $1::timestamp AT TIME ZONE $2")
        .bind(NaiveDateTime::new(date, time))
        .bind(zone)
        .fetch_one(conn)
        .await?)
}

async fn first_run(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
    start: NaiveDate,
    time: NaiveTime,
    zone: &str,
    rule: Recurrence,
    last_date: Option<NaiveDate>,
) -> Result<(NaiveDate, DateTime<Utc>)> {
    let today = local_date(conn, now, zone).await?;
    let mut earliest = last_date
        .and_then(|date| date.succ_opt())
        .map_or(today, |date| date.max(today));
    loop {
        let date = rule
            .next_on_or_after(start, earliest)
            .ok_or_else(|| Error::bad("This date and repetition pattern have no upcoming dates"))?;
        let at = utc_at(conn, date, time, zone).await?;
        if at >= now {
            return Ok((date, learning::validate_timestamp(at)?));
        }
        earliest = date
            .succ_opt()
            .expect("dates through year 9999 have a successor");
    }
}

pub async fn list(conn: &mut PgConnection, user: Uuid) -> Result<Vec<Schedule>> {
    Ok(sqlx::query_as(
        "SELECT * FROM metric_schedules WHERE user_id = $1 ORDER BY enabled DESC, next_run, id",
    )
    .bind(user)
    .fetch_all(conn)
    .await?)
}

pub async fn save(db: &PgPool, user: Uuid, edit: Option<Uuid>, form: &Form) -> Result<()> {
    let recurrence = form.recurrence()?;
    let amount = Decimal::from_str_exact(form.amount.trim())
        .map_err(|_| Error::bad("Enter a valid amount"))?;
    let language = learning::language(form.language.trim())?;
    let note = form.note.trim();
    if note.chars().count() > 500 || note.contains('\0') {
        return Err(Error::bad("Use a note of up to 500 characters"));
    }
    let start_date = form
        .start_date
        .parse::<NaiveDate>()
        .ok()
        .filter(|date| (1970..=9999).contains(&date.year()))
        .ok_or_else(|| Error::bad("Choose a start date between 1970 and 9999"))?;
    let local_time = NaiveTime::parse_from_str(&form.local_time, "%H:%M")
        .map_err(|_| Error::bad("Choose a time of day"))?;
    let timezone = form.timezone.trim();
    let mut tx = db.begin().await?;
    private_logs::require_plaintext(&mut tx, user).await?;
    learning::lock_metric(&mut tx, user, &form.metric).await?;
    let unit: String =
        sqlx::query_scalar("SELECT unit FROM metrics WHERE user_id = $1 AND key = $2")
            .bind(user)
            .bind(&form.metric)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| Error::bad("Choose one of your metrics"))?;
    learning::validate_amount(amount, &unit, false)?;
    let valid_zone: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT FROM pg_timezone_names WHERE name = $1)")
            .bind(timezone)
            .fetch_one(&mut *tx)
            .await?;
    if !valid_zone {
        return Err(Error::bad(
            "Choose an IANA time zone such as Europe/London or UTC",
        ));
    }
    let last_date = if let Some(id) = edit {
        sqlx::query_scalar::<_, Option<NaiveDate>>(
            "SELECT last_date FROM metric_schedules WHERE user_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(user)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(Error::missing)?
    } else {
        None
    };
    let (next_date, next_run) = first_run(
        &mut tx,
        Utc::now(),
        start_date,
        local_time,
        timezone,
        recurrence,
        last_date,
    )
    .await?;
    let sql = if edit.is_some() {
        "UPDATE metric_schedules SET metric=$3, amount=$4, language=$5, note=$6, start_date=$7,
         local_time=$8, timezone=$9, recurrence=$10, next_date=$11, next_run=$12
         WHERE user_id=$1 AND id=$2"
    } else {
        "INSERT INTO metric_schedules
         (user_id,id,metric,amount,language,note,start_date,local_time,timezone,recurrence,next_date,next_run)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) ON CONFLICT (id) DO NOTHING"
    };
    let result = sqlx::query(sql)
        .bind(user)
        .bind(edit.unwrap_or(form.request_id))
        .bind(&form.metric)
        .bind(amount)
        .bind(language)
        .bind(note)
        .bind(start_date)
        .bind(local_time)
        .bind(timezone)
        .bind(Json(recurrence))
        .bind(next_date)
        .bind(next_run)
        .execute(&mut *tx)
        .await?;
    if edit.is_some() && result.rows_affected() == 0 {
        return Err(Error::missing());
    }
    tx.commit().await?;
    Ok(())
}

pub async fn delete(db: &PgPool, user: Uuid, id: Uuid) -> Result<()> {
    let result = sqlx::query("DELETE FROM metric_schedules WHERE user_id = $1 AND id = $2")
        .bind(user)
        .bind(id)
        .execute(db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(Error::missing());
    }
    Ok(())
}

pub async fn set_enabled(db: &PgPool, user: Uuid, id: Uuid, enabled: bool) -> Result<()> {
    let mut tx = db.begin().await?;
    if enabled {
        private_logs::require_plaintext(&mut tx, user).await?;
    }
    let schedule: Schedule =
        sqlx::query_as("SELECT * FROM metric_schedules WHERE user_id = $1 AND id = $2 FOR UPDATE")
            .bind(user)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(Error::missing)?;
    if schedule.enabled != enabled {
        let (date, run) = if enabled {
            first_run(
                &mut tx,
                Utc::now(),
                schedule.start_date,
                schedule.local_time,
                &schedule.timezone,
                schedule.recurrence.0,
                schedule.last_date,
            )
            .await?
        } else {
            (schedule.next_date, schedule.next_run)
        };
        advance(&mut tx, id, enabled, schedule.last_date, date, run).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn advance(
    conn: &mut PgConnection,
    id: Uuid,
    enabled: bool,
    last_date: Option<NaiveDate>,
    date: NaiveDate,
    run: DateTime<Utc>,
) -> Result<()> {
    sqlx::query("UPDATE metric_schedules SET enabled=$2, last_date=$3, next_date=$4, next_run=$5 WHERE id=$1")
        .bind(id)
        .bind(enabled)
        .bind(last_date)
        .bind(date)
        .bind(run)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn tick(db: &PgPool, now: DateTime<Utc>) -> Result<()> {
    let due: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT s.id, s.user_id, s.metric FROM metric_schedules s JOIN accounts a ON a.id = s.user_id
         WHERE s.enabled AND s.next_run <= $1 AND NOT a.private_logs_enabled
         ORDER BY s.next_run, s.id",
    ).bind(now).fetch_all(db).await?;
    for (id, user, metric) in due {
        if let Err(error) = run_due(db, now, id, user, &metric).await {
            tracing::warn!(%id, %error, "Could not run metric schedule");
        }
    }
    Ok(())
}

async fn run_due(
    db: &PgPool,
    now: DateTime<Utc>,
    id: Uuid,
    user: Uuid,
    metric: &str,
) -> Result<()> {
    let mut tx = db.begin().await?;
    private_logs::require_plaintext(&mut tx, user).await?;
    // Follow the same lock order as metric deletion and plaintext entry creation.
    learning::lock_metric(&mut tx, user, metric).await?;
    let schedule: Option<Schedule> = sqlx::query_as(
        "SELECT * FROM metric_schedules WHERE id=$1 AND user_id=$2 AND metric=$3
         AND enabled AND next_run <= $4 FOR UPDATE SKIP LOCKED",
    )
    .bind(id)
    .bind(user)
    .bind(metric)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(schedule) = schedule else {
        return Ok(());
    };
    let mut date = schedule.next_date;
    let mut at = schedule.next_run;
    let mut enabled = true;
    let mut last_date = schedule.last_date;
    for _ in 0..32 {
        if at > now {
            break;
        }
        learning::add_event_in(
            &mut tx,
            user,
            &schedule.language,
            NewEvent {
                metric: schedule.metric.clone(),
                metric_unit: None,
                metric_label: None,
                amount: schedule.amount,
                source: "schedule".into(),
                language: Some(schedule.language.clone()),
                occurred_at: Some(at),
                external_id: Some(format!("{id}:{date}")),
                metadata: if schedule.note.is_empty() {
                    json!({})
                } else {
                    json!({"note": &schedule.note})
                },
            },
        )
        .await?;
        last_date = Some(date);
        let next = date.succ_opt().and_then(|day| {
            schedule
                .recurrence
                .0
                .next_on_or_after(schedule.start_date, day)
        });
        let Some(next) = next else {
            enabled = false;
            break;
        };
        let next_run = utc_at(&mut tx, next, schedule.local_time, &schedule.timezone).await?;
        if next_run.year() > 9999 {
            enabled = false;
            break;
        }
        date = next;
        at = next_run;
    }
    advance(&mut tx, id, enabled, last_date, date, at).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    #[test]
    fn daily_and_multi_weekday_recurrences_respect_intervals() {
        let start = date("2026-11-10");
        let daily = Recurrence {
            interval: 3,
            pattern: Pattern::Daily,
        };
        assert_eq!(
            daily.next_on_or_after(start, date("2026-11-14")),
            Some(date("2026-11-16"))
        );
        let weekly = Recurrence {
            interval: 2,
            pattern: Pattern::Weekly {
                weekdays: 0b0010010,
            },
        };
        assert_eq!(
            weekly.next_on_or_after(start, date("2026-11-11")),
            Some(date("2026-11-13"))
        );
        assert_eq!(
            weekly.next_on_or_after(start, date("2026-11-14")),
            Some(date("2026-11-24"))
        );
        assert_eq!(
            weekly.next_on_or_after(start, date("2026-11-01")),
            Some(start)
        );
    }

    #[sqlx::test(migrations = false)]
    #[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
    async fn due_jobs_catch_up_once_and_pause_with_private_logs(db: PgPool) {
        sqlx::migrate!().run(&db).await.unwrap();
        let user = Uuid::new_v4();
        let id = Uuid::new_v4();
        let mut conn = db.acquire().await.unwrap();
        sqlx::query("INSERT INTO accounts (id, username, display_name, password_hash) VALUES ($1, 'test', 'Test', '')")
            .bind(user).execute(&mut *conn).await.unwrap();
        learning::seed_metrics(&mut conn, user).await.unwrap();
        let start = date("2026-03-28");
        let time = NaiveTime::from_hms_opt(20, 0, 0).unwrap();
        let zone = "Europe/London";
        let first = utc_at(&mut conn, start, time, zone).await.unwrap();
        let through = utc_at(&mut conn, date("2026-03-30"), time, zone)
            .await
            .unwrap();
        let rule = Recurrence {
            interval: 1,
            pattern: Pattern::Daily,
        };
        sqlx::query(
            "INSERT INTO metric_schedules
             (id,user_id,metric,amount,language,note,start_date,local_time,timezone,recurrence,next_date,next_run)
             VALUES ($1,$2,'read_time',1,'ja','Book',$3,$4,$5,$6,$3,$7)",
        ).bind(id).bind(user).bind(start).bind(time).bind(zone).bind(Json(rule)).bind(first)
            .execute(&mut *conn).await.unwrap();
        drop(conn);
        let (a, b) = tokio::join!(tick(&db, through), tick(&db, through));
        a.unwrap();
        b.unwrap();
        let entries: Vec<(DateTime<Utc>, Decimal, String)> = sqlx::query_as(
            "SELECT occurred_at, amount, metadata->>'note' FROM events WHERE user_id=$1 AND source='schedule' ORDER BY occurred_at",
        ).bind(user).fetch_all(&db).await.unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].0, first);
        assert_eq!(entries[1].0 - entries[0].0, chrono::Duration::hours(23));
        assert_eq!(entries[2].0, through);
        assert!(
            entries
                .iter()
                .all(|(_, amount, note)| *amount == Decimal::ONE && note == "Book")
        );
        let mut conn = db.acquire().await.unwrap();
        let schedule = list(&mut conn, user).await.unwrap().pop().unwrap();
        assert_eq!(schedule.last_date, Some(date("2026-03-30")));
        assert_eq!(schedule.next_date, date("2026-03-31"));
        private_logs::set_enabled(&db, user, true).await.unwrap();
        assert!(!list(&mut conn, user).await.unwrap()[0].enabled);
        assert!(set_enabled(&db, user, id, true).await.is_err());
        private_logs::set_enabled(&db, user, false).await.unwrap();
        assert!(!list(&mut conn, user).await.unwrap()[0].enabled);
    }

    #[test]
    fn monthly_recurrences_skip_missing_days_and_find_ordinal_weekdays() {
        let start = date("2026-01-01");
        let monthly = |pattern| Recurrence {
            interval: 1,
            pattern,
        };
        assert_eq!(
            monthly(Pattern::MonthlyDay { day: 31 }).next_on_or_after(start, date("2026-02-01")),
            Some(date("2026-03-31"))
        );
        assert_eq!(
            monthly(Pattern::MonthlyWeekday {
                ordinal: 0,
                weekday: 4
            })
            .next_on_or_after(start, date("2026-02-01")),
            Some(date("2026-02-06"))
        );
        assert_eq!(
            monthly(Pattern::MonthlyWeekday {
                ordinal: 4,
                weekday: 4
            })
            .next_on_or_after(start, date("2026-02-01")),
            Some(date("2026-05-29"))
        );
        assert_eq!(
            monthly(Pattern::MonthlyWeekday {
                ordinal: 5,
                weekday: 4
            })
            .next_on_or_after(start, date("2026-02-01")),
            Some(date("2026-02-27"))
        );
        let impossible = Recurrence {
            interval: 12,
            pattern: Pattern::MonthlyDay { day: 30 },
        };
        assert_eq!(
            impossible.next_on_or_after(date("2026-02-01"), date("2026-02-01")),
            None
        );
    }
}
