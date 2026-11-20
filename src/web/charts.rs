use leptos::prelude::*;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::Serialize;

use crate::learning::{Point, Series};

use super::components::amount;

#[derive(Serialize)]
pub struct Plot<'a> {
    pub kind: &'a str,
    pub label: &'a str,
    pub unit: &'a str,
    pub labels: Vec<String>,
    pub values: Vec<Option<f64>>,
    pub ceiling: Option<f64>,
    pub checkpoints: Vec<(i64, f64)>,
    pub details: Vec<String>,
    pub color: &'a str,
}

pub fn plot<F: IntoView>(data: Plot<'_>, fallback: F) -> impl IntoView + use<F> {
    let data = serde_json::to_string(&data).expect("serializable chart data");
    view! {
        <div class="plot" data-plot=data>
            <div class="plot-fallback">{fallback}</div>
        </div>
    }
}

fn date_labels(series: &Series) -> Vec<String> {
    series
        .points
        .iter()
        .map(|point| point.date.format("%d %b %Y").to_string())
        .collect()
}

fn values(series: &Series) -> Vec<Option<f64>> {
    series
        .points
        .iter()
        .map(|point| point.value.and_then(|value| value.to_f64()))
        .collect()
}

fn position(value: Decimal, minimum: Decimal, maximum: Decimal, top: f64, bottom: f64) -> f64 {
    let ratio = (value - minimum) / (maximum - minimum);
    bottom - ratio.to_f64().unwrap_or_default() * (bottom - top)
}

fn axis_value(value: Decimal) -> String {
    value.round_dp(2).normalize().to_string()
}

pub fn activity(series: Series) -> impl IntoView {
    let minimum = series
        .points
        .iter()
        .filter_map(|point| point.value)
        .min()
        .unwrap_or_default()
        .min(Decimal::ZERO);
    let maximum = series
        .points
        .iter()
        .filter_map(|point| point.value)
        .max()
        .unwrap_or_default()
        .max(Decimal::ONE);
    let zero = position(Decimal::ZERO, minimum, maximum, 29.0, 147.0);
    let mut path = String::new();
    let mut connected = false;
    let marks = series.points.iter().enumerate().map(|(index, point)| {
        let x = 88 + index as i32 * 76;
        let date = point.date.format("%d %b").to_string();
        if let Some(value) = point.value {
            let y = position(value, minimum, maximum, 29.0, 147.0);
            let command = if connected { 'L' } else { 'M' };
            path.push_str(&format!("{command}{x},{y:.2} "));
            connected = true;
        } else {
            connected = false;
        }
        let mark = point.value.filter(|value| !value.is_zero()).map(|value| {
            let y = position(value, minimum, maximum, 29.0, 147.0);
            let label_y = if y > zero { y + 13.0 } else { y - 8.0 };
            let value_label = value.normalize().to_string();
            let detail = if series.metric.unit == "percentage" {
                format!("{value_label} percentage points")
            } else {
                amount(Some(value), &series.metric.unit)
            };
            view! {
                <circle class="chart-bar" cx=x cy=y r="2.8"><title>{format!("{date}: {detail}")}</title></circle>
                <text class="chart-label chart-value" x=x y=label_y text-anchor="middle">{value_label}</text>
            }
        });
        view! {
            <g>
                {mark}
                <text class="chart-label" x=x y="178" text-anchor="middle">{date}</text>
            </g>
        }
    }).collect_view();
    let labels = series
        .points
        .iter()
        .map(|point| {
            let date = point.date.format("%d %b").to_string();
            format!(
                "{date}: {}",
                point.value.map_or("unavailable".into(), |value| {
                    if value.is_zero() {
                        "no activity".into()
                    } else {
                        value.normalize().to_string()
                    }
                })
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let fallback = view! {
        <svg class="chart activity-chart" viewBox="0 0 595 188" role="img" aria-label=format!("Daily changes in {}. {labels}", series.metric.label)>
            <path class="chart-grid" d=format!("M50 29H582 M50 88H582 M50 147H582 M50 {zero}H582") />
            <path class="chart-line" d=path />
            {marks}
        </svg>
    };
    plot(
        Plot {
            kind: "activity",
            label: &series.metric.label,
            unit: if series.metric.unit == "percentage" {
                "percentage points"
            } else {
                &series.metric.unit
            },
            labels: date_labels(&series),
            values: values(&series),
            ceiling: None,
            checkpoints: vec![],
            details: vec![],
            color: "blue",
        },
        fallback,
    )
}

pub fn history(series: Series) -> impl IntoView {
    let maximum = if series.metric.unit == "percentage" {
        Decimal::ONE_HUNDRED
    } else {
        series
            .points
            .iter()
            .filter_map(|point| point.value)
            .chain(series.checkpoints.iter().map(|point| point.amount))
            .max()
            .unwrap_or_default()
            .max(Decimal::ONE)
    };
    let number_of_steps = series.points.len().saturating_sub(1).max(1) as f64;
    let x_for = |index: usize| 3.0 + (index as f64 * 994.0 / number_of_steps);
    let y_for = |value: Decimal| position(value, Decimal::ZERO, maximum, 4.0, 236.0);
    let mut path = String::new();
    let mut connected = false;
    for (index, point) in series.points.iter().enumerate() {
        if let Some(value) = point.value {
            let x = x_for(index);
            let y = y_for(value);
            if connected {
                path.push_str(&format!("H{x:.2}V{y:.2} "));
            } else {
                path.push_str(&format!("M{x:.2},{y:.2} "));
            }
            connected = true;
        } else {
            connected = false;
        }
    }
    let scale = (0..=4)
        .rev()
        .map(|index| {
            let value = maximum * Decimal::from(index) / Decimal::from(4);
            let label = match series.metric.unit.as_str() {
                "percentage" => format!("{}%", axis_value(value)),
                "hours" => format!("{} h", axis_value(value)),
                _ => axis_value(value),
            };
            view! { <span>{label}</span> }
        })
        .collect_view();
    let last_index = series.points.len().saturating_sub(1);
    let dates = (0..=4)
        .map(|index| index * last_index / 4)
        .map(|index| {
            view! { <span>{series.points[index].date.format("%d %b").to_string()}</span> }
        })
        .collect_view();
    let last = series
        .points
        .last()
        .and_then(|point| point.value)
        .map(|value| {
            view! {
                <circle class="chart-marker" cx=x_for(last_index) cy=y_for(value) r="1">
                    <title>{amount(Some(value), &series.metric.unit)}</title>
                </circle>
            }
        });
    let checkpoints = series
        .checkpoints
        .iter()
        .map(|checkpoint| {
            let index = (checkpoint.date - series.from).num_days() as usize;
            let date = checkpoint.date.format("%d %b %Y");
            let value = amount(Some(checkpoint.amount), &series.metric.unit);
            view! {
                <circle class="chart-checkpoint" cx=x_for(index) cy=y_for(checkpoint.amount) r="1">
                    <title>{format!("Checkpoint on {date}: {value}")}</title>
                </circle>
            }
        })
        .collect_view();
    let latest_checkpoint = series.checkpoints.last().map(|checkpoint| {
        let date = checkpoint.date.format("%d %b %Y");
        let value = amount(Some(checkpoint.amount), &series.metric.unit);
        format!("Latest checkpoint was {value} on {date}.")
    });
    let description = history_description(&series.points, &series.metric.unit);
    let fallback = view! {
        <div class="history-plot">
            <div class="history-scale" aria-hidden="true">{scale}</div>
            <svg viewBox="0 0 1000 240" preserveAspectRatio="none" role="img"
                aria-label=format!("{} over time. {description}", series.metric.label)>
                <path class="chart-grid" d="M0 4H1000 M0 62H1000 M0 120H1000 M0 178H1000 M0 236H1000" />
                <path class="chart-line" d=path />
                {last}
                {checkpoints}
            </svg>
            <div class="history-dates" aria-hidden="true">{dates}</div>
        </div>
    };
    let chart = plot(
        Plot {
            kind: "step",
            label: &series.metric.label,
            unit: &series.metric.unit,
            labels: date_labels(&series),
            values: values(&series),
            ceiling: (series.metric.unit == "percentage").then_some(100.0),
            checkpoints: series
                .checkpoints
                .iter()
                .filter_map(|checkpoint| {
                    Some((
                        (checkpoint.date - series.from).num_days(),
                        checkpoint.amount.to_f64()?,
                    ))
                })
                .collect(),
            details: vec![],
            color: "blue",
        },
        fallback,
    );
    view! {
        {chart}
        {latest_checkpoint.map(|label| view! { <p class="history-checkpoint-label">{label}</p> })}
    }
}

fn history_description(points: &[Point], unit: &str) -> String {
    match (
        points.iter().find_map(|point| point.value),
        points.last().and_then(|point| point.value),
    ) {
        (Some(start), Some(end)) => format!(
            "First value {}, latest value {}.",
            amount(Some(start), unit),
            amount(Some(end), unit)
        ),
        _ => "No data in this range.".into(),
    }
}
