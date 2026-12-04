use aikyatchi::{
    ChartAnnotation, ChartAxis, ChartOptions, ChartPoint, ColumnChart, ColumnEntry, LineChart,
    LineCurve,
};
use leptos::prelude::*;
use rust_decimal::prelude::ToPrimitive;

use crate::learning::{Point, Series};

use super::components::amount;

fn unit_suffix(unit: &str) -> &'static str {
    match unit {
        "hours" => " h",
        "percentage" => "%",
        _ => "",
    }
}

pub fn activity(series: Series) -> impl IntoView {
    let points = series
        .points
        .iter()
        .map(|point| {
            let mut entry = ChartPoint::new(
                point.date.to_string(),
                point.date.format("%d %b %Y").to_string(),
                point.value.and_then(|value| value.to_f64()),
            );
            entry.axis_label = Some(point.date.format("%d %b").to_string());
            entry
        })
        .collect::<Vec<_>>();
    let options = ChartOptions {
        height: 224,
        column_entry: ColumnEntry::Grow,
        column_opacity: 0.86,
        column_radius: 5.0,
        column_width: 0.78,
        entry_ms: 680,
        show_zero_line: true,
        negative_color: Some("var(--ak-danger)".into()),
        unit: if series.metric.unit == "percentage" {
            " pp".into()
        } else {
            unit_suffix(&series.metric.unit).into()
        },
        ..Default::default()
    };

    view! { <ColumnChart label=format!("Daily changes in {}", series.metric.label) points=points options=options /> }
}

fn active_history_slice(points: &[Point]) -> &[Point] {
    let start = points
        .iter()
        .position(|point| point.value.is_some_and(|value| !value.is_zero()))
        .map(|index| {
            if index > 0 && index + 1 == points.len() {
                index - 1
            } else {
                index
            }
        })
        .unwrap_or(0);
    &points[start..]
}

pub fn history(series: Series) -> impl IntoView {
    let visible = active_history_slice(&series.points);
    let first_date = visible.first().map(|point| point.date);
    let mut checkpoints = series
        .checkpoints
        .iter()
        .skip_while(|checkpoint| first_date.is_some_and(|date| checkpoint.date < date))
        .peekable();
    let points = visible
        .iter()
        .map(|point| {
            let mut entry = ChartPoint::new(
                point.date.to_string(),
                point.date.format("%d %b %Y").to_string(),
                point.value.and_then(|value| value.to_f64()),
            );
            entry.axis_label = Some(point.date.format("%d %b").to_string());
            if checkpoints
                .peek()
                .is_some_and(|checkpoint| checkpoint.date == point.date)
            {
                let checkpoint = checkpoints.next().expect("matching checkpoint");
                entry.annotation = checkpoint.amount.to_f64().map(|value| ChartAnnotation {
                    label: "Checkpoint".into(),
                    value,
                });
            }
            entry
        })
        .collect::<Vec<_>>();
    let description = series.checkpoints.last().map(|checkpoint| {
        let date = checkpoint.date.format("%d %b %Y");
        let value = amount(Some(checkpoint.amount), &series.metric.unit);
        format!("Latest checkpoint was {value} on {date}.")
    });
    let options = ChartOptions {
        curve: LineCurve::Step,
        x_axis: ChartAxis {
            title: None,
            ticks: 5,
        },
        maximum: (series.metric.unit == "percentage").then_some(100.0),
        unit: unit_suffix(&series.metric.unit).into(),
        ..Default::default()
    };

    view! {
        <LineChart label=format!("{} over time", series.metric.label)
            points=points options=options description=description.unwrap_or_default() />
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    use super::*;

    fn point(day: u32, value: Option<i64>) -> Point {
        Point {
            date: NaiveDate::from_ymd_opt(2026, 11, day).unwrap(),
            value: value.map(Decimal::from),
        }
    }

    #[test]
    fn daily_activity_renders_inspectable_values_and_grow_motion() {
        let points = vec![
            point(1, Some(2)),
            point(2, Some(7)),
            point(3, Some(0)),
            point(4, Some(4)),
            point(5, Some(9)),
            point(6, Some(-2)),
            point(7, Some(6)),
        ];
        let series = Series {
            metric: crate::learning::Metric {
                key: "immersion".into(),
                label: "Immersion".into(),
                unit: "hours".into(),
                kind: "standard".into(),
            },
            from: points[0].date,
            to: points[6].date,
            points,
            checkpoints: Vec::new(),
        };
        let html = Owner::new().with(|| activity(series).into_view().to_html());
        assert!(html.contains("data-ak-column-highlight"));
        assert_eq!(html.matches(r#"class="ak-chart-column-value""#).count(), 6);
        assert!(html.contains("0 h</td>"));
        assert!(html.contains("7 h</span>"));
        assert!(html.contains("grow"));
    }

    #[test]
    fn trims_leading_pre_activity_zeros_without_hiding_active_history() {
        let points = vec![
            point(1, Some(0)),
            point(2, Some(0)),
            point(3, Some(20)),
            point(4, Some(20)),
            point(5, Some(35)),
        ];
        let trimmed = active_history_slice(&points);
        assert_eq!(trimmed.len(), 3);
        assert_eq!(
            trimmed[0].date,
            NaiveDate::from_ymd_opt(2026, 11, 3).unwrap()
        );

        let single_last = vec![point(1, Some(0)), point(2, Some(0)), point(3, Some(10))];
        let trimmed_last = active_history_slice(&single_last);
        assert_eq!(trimmed_last.len(), 2);
        assert_eq!(
            trimmed_last[0].date,
            NaiveDate::from_ymd_opt(2026, 11, 2).unwrap()
        );

        let all_zero = vec![point(1, Some(0)), point(2, Some(0))];
        assert_eq!(active_history_slice(&all_zero).len(), 2);
    }
}
