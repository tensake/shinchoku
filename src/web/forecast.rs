use aikyatchi::{Badge, Button, ButtonType, ButtonVariant, Field, Section, Table, Tone};
use chrono::{Days, NaiveDate, Utc};
use leptos::prelude::*;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    error::Result,
    learning::{self, Filter, SeriesMode},
};

#[derive(Clone, Copy)]
struct Pace {
    current: Decimal,
    per_day: Decimal,
    today: NaiveDate,
}

impl Pace {
    fn days(self, goal: Decimal) -> Option<u64> {
        if self.current >= goal {
            return Some(0);
        }
        if self.per_day <= Decimal::ZERO {
            return None;
        }
        Some(
            ((goal - self.current) / self.per_day)
                .ceil()
                .to_u64()
                .unwrap_or(u64::MAX),
        )
    }

    fn estimate(self, goal: Decimal) -> String {
        forecast_date(self.today, self.days(goal))
    }
}

fn forecast_date(today: NaiveDate, days: Option<u64>) -> String {
    match days {
        None => "More history needed".into(),
        Some(0) => "Target reached".into(),
        Some(days) if days <= 365 * 10 => today.checked_add_days(Days::new(days)).map_or_else(
            || "Date unavailable".into(),
            |date| date.format("%d %b %Y").to_string(),
        ),
        Some(_) => "Over 10 years at this pace".into(),
    }
}

async fn pace(db: &PgPool, user: Uuid, language: &str, metric: &str) -> Result<Pace> {
    let today = Utc::now().date_naive();
    let from = today
        .checked_sub_days(Days::new(90))
        .expect("valid lookback");
    let filter = || Filter {
        metric: Some(metric.to_owned()),
        language: Some(language.to_owned()),
        from: Some(from),
        to: today.succ_opt(),
        ..Filter::default()
    };
    let (history, changes) = tokio::try_join!(
        learning::series(db, user, filter(), SeriesMode::Running),
        learning::series(db, user, filter(), SeriesMode::Change)
    )?;
    let current = history
        .points
        .last()
        .and_then(|point| point.value)
        .unwrap_or_default();
    let days = changes
        .points
        .iter()
        .filter(|point| point.date < today)
        .collect::<Vec<_>>();
    let first = days
        .iter()
        .position(|p| p.value.is_some_and(|n| !n.is_zero()));
    let per_day = first.map_or(Decimal::ZERO, |first| {
        // Use the first changed day as the baseline. A starting total may be an opening import.
        let observations = &days[first + 1..];
        if observations.len() < 14
            || !observations
                .iter()
                .any(|point| point.value.is_some_and(|v| v > Decimal::ZERO))
        {
            return Decimal::ZERO;
        }
        observations
            .iter()
            .filter_map(|point| point.value)
            .sum::<Decimal>()
            / Decimal::from(observations.len())
    });
    Ok(Pace {
        current,
        per_day,
        today,
    })
}

pub async fn panel(
    db: &PgPool,
    user: Uuid,
    language: &str,
    metric: &str,
    target: Option<Decimal>,
) -> Result<impl IntoView + use<>> {
    let selected = learning::metric(db, user, metric).await?;
    let goal = target.filter(|target| {
        *target > Decimal::ZERO
            && if selected.unit == "percentage" {
                *target <= Decimal::ONE_HUNDRED
            } else {
                *target <= Decimal::from(1_000_000_000)
                    && (selected.unit != "count" || target.fract().is_zero())
            }
    });
    let result = if let Some(goal) = goal {
        Some(pace(db, user, language, metric).await?.estimate(goal))
    } else {
        target.map(|_| "Enter a positive target in this metric's unit".into())
    };
    let milestones = if language == "ja" {
        let (vocabulary, kanji) = tokio::try_join!(
            pace(db, user, language, "vocabulary"),
            pace(db, user, language, "kanji"),
        )?;
        let rows = [
            ("N5", 800, 100),
            ("N4", 1_500, 300),
            ("N3", 3_750, 650),
            ("N2", 6_000, 1_000),
            ("N1", 10_000, 2_000),
        ]
        .into_iter()
        .map(|(name, words, characters)| {
            let days = vocabulary
                .days(words.into())
                .zip(kanji.days(characters.into()))
                .map(|(words, kanji)| words.max(kanji));
            let estimate = forecast_date(vocabulary.today, days);
            view! {
                <tr>
                    <th scope="row"><Badge tone=Tone::Info>{name}</Badge></th>
                    <td data-align="end">{words}</td>
                    <td data-align="end">{characters}</td>
                    <td>{estimate}</td>
                </tr>
            }
        })
        .collect_view();
        Some(view! {
            <div class="ak-stack">
                <div>
                    <h3>"JLPT study milestones"</h3>
                    <p class="muted">"A milestone date estimates when both study targets will be met. The targets are approximate. Exam readiness also depends on grammar, reading and listening."</p>
                </div>
                <Table label="JLPT study milestones"
                    head=|| view! {
                        <tr>
                            <th scope="col">"Level"</th>
                            <th scope="col" data-align="end">"Word target"</th>
                            <th scope="col" data-align="end">"Kanji target"</th>
                            <th scope="col">"Estimated milestone"</th>
                        </tr>
                    }>
                    {rows}
                </Table>
            </div>
        })
    } else {
        None
    };
    let metric = metric.to_owned();
    let label = selected.label;
    Ok(view! {
        <Section title="Learning forecasts"
            description="Estimates use up to 90 days of net growth, including days without activity. They appear after at least two weeks of data with a positive pace.">
            <div id="forecasts" class="ak-stack">
                {milestones}
                <div class="ak-stack">
                    <h3>{format!("{label} goal")}</h3>
                    <form class="filter-grid" action="/data#forecasts">
                        <input type="hidden" name="chart_metric" value=metric />
                        <Field label=format!("Target ({})", selected.unit)>
                            <input class="ak-input" type="number" name="target" min="0.000001" step="any" required value=target.map(|value| value.to_string()).unwrap_or_default() />
                        </Field>
                        <Button variant=ButtonVariant::Secondary kind=ButtonType::Submit>"Estimate date"</Button>
                        {result.map(|result| view! { <output class="forecast-output"><Badge tone=Tone::Info>{result}</Badge></output> })}
                    </form>
                </div>
            </div>
        </Section>
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forecasts_only_positive_growth_and_rounds_up_to_a_day() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 19).unwrap();
        let pace = Pace {
            current: 10.into(),
            per_day: 2.into(),
            today,
        };
        assert_eq!(pace.estimate(15.into()), "22 Nov 2026");
        assert_eq!(pace.estimate(10.into()), "Target reached");
        assert_eq!(
            Pace {
                per_day: 0.into(),
                ..pace
            }
            .estimate(15.into()),
            "More history needed"
        );
    }
}
