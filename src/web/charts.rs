use aikyatchi::{
    ChartAnnotation, ChartAxis, ChartOptions, ChartPoint, ColumnChart, LineChart, LineCurve,
};
use leptos::prelude::*;
use rust_decimal::prelude::ToPrimitive;

use super::components::amount;
use crate::{immersion::Bucket, learning::Series};

pub fn activity(series: Series) -> impl IntoView {
    let unit_suffix = match series.metric.unit.as_str() {
        "hours" => " h",
        "percentage" => " pp",
        _ => "",
    };
    let points: Vec<ChartPoint> = series
        .points
        .iter()
        .map(|point| {
            let key = point.date.to_string();
            let date = point.date.format("%d %b").to_string();
            let val = point.value.and_then(|v| v.to_f64());
            let mut cp = ChartPoint::new(key, date, val);
            if point.value.is_some_and(|v| v.is_zero()) {
                cp.detail = Some("no activity".into());
            }
            cp
        })
        .collect();

    let options = ChartOptions {
        height: 220,
        show_zero_line: true,
        color: "var(--ak-accent)".into(),
        negative_color: Some("var(--ak-danger)".into()),
        column_opacity: 0.85,
        unit: unit_suffix.into(),
        ..Default::default()
    };

    view! {
        <ColumnChart label=format!("Daily changes in {}", series.metric.label)
            points=points
            options=options />
    }
}

pub fn history(series: Series) -> impl IntoView {
    let unit_suffix = match series.metric.unit.as_str() {
        "hours" => " h",
        "percentage" => "%",
        _ => "",
    };
    let mut points: Vec<ChartPoint> = series
        .points
        .iter()
        .map(|point| {
            let key = point.date.to_string();
            let axis = point.date.format("%d %b").to_string();
            let label = point.date.format("%d %b %Y").to_string();
            let val = point.value.and_then(|v| v.to_f64());
            let mut cp = ChartPoint::new(key, label, val);
            cp.axis_label = Some(axis);
            cp
        })
        .collect();

    for checkpoint in &series.checkpoints {
        let index = (checkpoint.date - series.from).num_days();
        if index >= 0 && (index as usize) < points.len() {
            if let Some(val) = checkpoint.amount.to_f64() {
                points[index as usize].annotation = Some(ChartAnnotation {
                    label: "Checkpoint".into(),
                    value: val,
                });
            }
        }
    }

    let latest_checkpoint = series.checkpoints.last().map(|checkpoint| {
        let date = checkpoint.date.format("%d %b %Y");
        let value = amount(Some(checkpoint.amount), &series.metric.unit);
        format!("Latest checkpoint was {value} on {date}.")
    });

    let options = ChartOptions {
        height: 256,
        maximum: (series.metric.unit == "percentage").then_some(100.0),
        curve: LineCurve::Step,
        unit: unit_suffix.into(),
        ..Default::default()
    };

    view! {
        <LineChart label=format!("{} over time", series.metric.label)
            points=points
            options=options />
        {latest_checkpoint.map(|label| view! { <p class="history-checkpoint-label">{label}</p> })}
    }
}

pub fn compact_line(
    color: &'static str,
    label: &'static str,
    points: &[(&str, Option<f64>)],
    maximum: f64,
    unit: &'static str,
) -> impl IntoView + use<> {
    let empty = !points.iter().any(|(_, v)| v.is_some());
    let chart_points: Vec<ChartPoint> = points
        .iter()
        .map(|(name, value)| ChartPoint::new(*name, *name, *value))
        .collect();
    let css_color = if color == "yellow" {
        "var(--ak-warning)"
    } else {
        "var(--ak-accent)"
    };
    let options = ChartOptions {
        height: 170,
        maximum: Some(maximum),
        color: css_color.into(),
        unit: unit.into(),
        y_axis: ChartAxis {
            title: None,
            ticks: 3,
        },
        show_data_table: false,
        ..Default::default()
    };
    view! {
        <div class="compact-plot">
            <h3>{label}</h3>
            {if empty {
                view! { <p class="muted">"No samples yet."</p> }.into_any()
            } else {
                view! { <LineChart label=label points=chart_points options=options /> }.into_any()
            }}
        </div>
    }
}

pub fn free_flow_chart(points: Vec<Bucket>) -> impl IntoView {
    let chart_points: Vec<ChartPoint> = points
        .into_iter()
        .map(|point| {
            let score = 100.0 * point.uninterrupted.min(point.viewed) / point.viewed;
            let mut cp = ChartPoint::new(point.label.clone(), point.label, Some(score));
            cp.detail = Some(format!("{:.0} viewed lines", point.viewed));
            cp
        })
        .collect();
    let options = ChartOptions {
        height: 220,
        maximum: Some(100.0),
        unit: "%".into(),
        ..Default::default()
    };
    view! {
        <LineChart label="Free-flow viewing" points=chart_points options=options />
    }
}
