use aikyatchi::{ChartAnnotation, ChartAxis, ChartOptions, ChartPoint, LineChart, LineCurve};
use leptos::prelude::*;
use rust_decimal::prelude::ToPrimitive;

use crate::learning::Series;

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
        show_points: true,
        show_zero_line: true,
        unit: if series.metric.unit == "percentage" {
            " pp".into()
        } else {
            unit_suffix(&series.metric.unit).into()
        },
        ..Default::default()
    };

    view! { <LineChart label=format!("Daily changes in {}", series.metric.label) points=points options=options /> }
}

pub fn history(series: Series) -> impl IntoView {
    let mut checkpoints = series.checkpoints.iter().peekable();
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
