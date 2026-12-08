use std::{collections::BTreeMap, sync::LazyLock};

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    error::{Error, Result},
    learning::{self, Filter},
};

#[derive(Serialize)]
pub struct Preset {
    pub key: &'static str,
    pub version: u8,
    pub metrics: &'static [Definition],
}

#[derive(Serialize)]
pub struct Definition {
    pub key: &'static str,
    #[serde(rename = "type")]
    pub unit: &'static str,
    pub target: u32,
    pub weight: u8,
    pub event_metrics: &'static [&'static str],
}

pub const PRESETS: &[Preset] = &[
    Preset {
        key: "tenset",
        version: 1,
        metrics: &[
            Definition {
                key: "vocabulary",
                unit: "count",
                target: 15000,
                weight: 82,
                event_metrics: &["vocabulary"],
            },
            Definition {
                key: "kanji",
                unit: "count",
                target: 2136,
                weight: 11,
                event_metrics: &["kanji"],
            },
            Definition {
                key: "grammar",
                unit: "percentage",
                target: 100,
                weight: 7,
                event_metrics: &["grammar"],
            },
        ],
    },
    Preset {
        key: "viiset",
        version: 1,
        metrics: &[
            Definition {
                key: "vocabulary",
                unit: "count",
                target: 10000,
                weight: 45,
                event_metrics: &["vocabulary"],
            },
            Definition {
                key: "immersion",
                unit: "hours",
                target: 1500,
                weight: 40,
                event_metrics: &["watch_time", "read_time", "listen_time"],
            },
            Definition {
                key: "output",
                unit: "hours",
                target: 100,
                weight: 10,
                event_metrics: &["speak_time", "write_time"],
            },
            Definition {
                key: "grammar",
                unit: "percentage",
                target: 100,
                weight: 5,
                event_metrics: &["grammar"],
            },
        ],
    },
];

/// `viiset` preset variant when Miiru Grammar Trainer events are recorded (`source = 'miiru'`).
/// Increases Grammar weight to 10% and rebalances Vocabulary (42%) and Immersion (38%).
pub const VIISET_MIIRU_GRAMMAR: Preset = Preset {
    key: "viiset",
    version: 1,
    metrics: &[
        Definition {
            key: "vocabulary",
            unit: "count",
            target: 10000,
            weight: 42,
            event_metrics: &["vocabulary"],
        },
        Definition {
            key: "immersion",
            unit: "hours",
            target: 1500,
            weight: 38,
            event_metrics: &["watch_time", "read_time", "listen_time"],
        },
        Definition {
            key: "output",
            unit: "hours",
            target: 100,
            weight: 10,
            event_metrics: &["speak_time", "write_time"],
        },
        Definition {
            key: "grammar",
            unit: "percentage",
            target: 100,
            weight: 10,
            event_metrics: &["grammar"],
        },
    ],
};

pub fn effective_preset(base: &'static Preset, miiru_grammar: bool) -> &'static Preset {
    if miiru_grammar && base.key == "viiset" {
        &VIISET_MIIRU_GRAMMAR
    } else {
        base
    }
}

/// Returns `Some(amount)` when the latest Miiru grammar event is enabled,
/// or `None` when Miiru grammar has never been sent or was explicitly disabled
/// (`metadata->>'enabled' = 'false'`).
pub async fn miiru_grammar_override(db: &PgPool, user: Uuid) -> Result<Option<Decimal>> {
    let row: Option<(Decimal, serde_json::Value)> = sqlx::query_as(
        "SELECT amount, metadata FROM events
         WHERE user_id = $1 AND language = 'ja' AND metric = 'grammar' AND source = 'miiru'
         ORDER BY occurred_at DESC, id DESC
         LIMIT 1",
    )
    .bind(user)
    .fetch_optional(db)
    .await?;
    Ok(row.and_then(|(amount, metadata)| {
        if metadata.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
            None
        } else {
            Some(amount)
        }
    }))
}

/// Returns the latest non-Miiru (manual / external) grammar percentage snapshot.
async fn manual_grammar_snapshot(db: &PgPool, user: Uuid) -> Result<Option<Decimal>> {
    let amount: Option<Decimal> = sqlx::query_scalar(
        "SELECT amount FROM events
         WHERE user_id = $1 AND language = 'ja' AND metric = 'grammar' AND source <> 'miiru'
         ORDER BY occurred_at DESC, id DESC
         LIMIT 1",
    )
    .bind(user)
    .fetch_optional(db)
    .await?;
    Ok(amount)
}

/// Resolves the active Japanese `grammar` total in `totals` based on whether Miiru grammar is
/// currently enabled (`Some(pct)`) or disabled (restoring the latest manual non-Miiru snapshot).
/// Returns `true` if Miiru grammar is currently enabled.
pub async fn resolve_miiru_grammar_total(
    db: &PgPool,
    user: Uuid,
    totals: &mut [learning::Total],
) -> Result<bool> {
    let miiru = miiru_grammar_override(db, user).await?;
    let resolved = match miiru {
        Some(pct) => Some(pct),
        None => manual_grammar_snapshot(db, user).await?,
    };
    if let Some(grammar_total) = totals.iter_mut().find(|t| t.key == "grammar") {
        grammar_total.value = resolved;
    }
    Ok(miiru.is_some())
}

pub fn preset(key: &str) -> Result<&'static Preset> {
    PRESETS
        .iter()
        .find(|preset| preset.key == key)
        .ok_or_else(|| Error::bad("Preset must be tenset or viiset"))
}

#[derive(Deserialize, Serialize)]
struct StageDetails {
    title: String,
    jp_title: String,
    description: String,
}

static STAGES: LazyLock<Vec<StageDetails>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("japanese_stages.json"))
        .expect("built-in Japanese progress stages are valid")
});

#[derive(Serialize)]
pub struct Stage {
    pub stage: usize,
    #[serde(flatten)]
    details: &'static StageDetails,
    #[serde(rename = "minPercentage")]
    min: Decimal,
    #[serde(rename = "maxPercentage")]
    max: Decimal,
}

impl Stage {
    pub fn title(&self) -> &str {
        &self.details.title
    }

    pub fn description(&self) -> &str {
        &self.details.description
    }
}

#[derive(Serialize)]
pub struct ProgressMetric {
    pub current: Decimal,
    target: u32,
    weight: u8,
    #[serde(rename = "type")]
    unit: &'static str,
}

#[derive(Serialize)]
pub struct Progress {
    pub percentage: Decimal,
    preset: &'static str,
    #[serde(rename = "totalStages")]
    total_stages: usize,
    pub stage: Stage,
    metrics: BTreeMap<&'static str, ProgressMetric>,
    #[serde(rename = "_version_")]
    version: u8,
}

pub fn calculate(
    preset: &Preset,
    values: BTreeMap<String, Decimal>,
    strict: bool,
) -> Result<Progress> {
    if strict
        && (values.len() != preset.metrics.len()
            || preset.metrics.iter().any(|m| !values.contains_key(m.key)))
    {
        return Err(Error::bad(
            "Provide one value for every metric in the selected preset",
        ));
    }
    let mut percentage = Decimal::ZERO;
    let mut metrics = BTreeMap::new();
    for metric in preset.metrics {
        let value = values.get(metric.key).copied().unwrap_or_default();
        let target = Decimal::from(metric.target);
        if value < Decimal::ZERO
            || (metric.unit == "count" && !value.fract().is_zero())
            || (metric.unit == "percentage" && value > target)
        {
            return Err(Error::bad(format!("Invalid value for {}", metric.key)));
        }
        let current = value.min(target);
        percentage += current * Decimal::from(metric.weight) / target;
        metrics.insert(
            metric.key,
            ProgressMetric {
                current,
                target: metric.target,
                weight: metric.weight,
                unit: metric.unit,
            },
        );
    }
    let percentage = percentage.round_dp(2);
    let stage_width = Decimal::from(3);
    let index = (0..STAGES.len())
        .rfind(|i| percentage >= Decimal::from(*i) * stage_width)
        .unwrap_or(0);
    let stage = Stage {
        stage: index + 1,
        details: &STAGES[index],
        min: Decimal::from(index) * stage_width,
        max: (Decimal::from(index + 1) * stage_width - Decimal::new(1, 2))
            .min(Decimal::ONE_HUNDRED),
    };
    Ok(Progress {
        percentage,
        preset: preset.key,
        total_stages: STAGES.len(),
        stage,
        metrics,
        version: preset.version,
    })
}

pub async fn from_events(db: &PgPool, user: Uuid, preset: &'static Preset) -> Result<Progress> {
    let mut totals = learning::totals(
        db,
        user,
        Filter {
            language: Some("ja".into()),
            ..Filter::default()
        },
    )
    .await?;
    let miiru_enabled = resolve_miiru_grammar_total(db, user, &mut totals).await?;
    let active_preset = effective_preset(preset, miiru_enabled);
    from_totals(&totals, active_preset)
}

pub fn from_totals(totals: &[learning::Total], preset: &Preset) -> Result<Progress> {
    let values = preset
        .metrics
        .iter()
        .map(|metric| {
            let sum = totals
                .iter()
                .filter(|total| metric.event_metrics.contains(&total.key.as_str()))
                .filter_map(|total| total.value)
                .sum();
            (metric.key.to_owned(), sum)
        })
        .collect();
    calculate(preset, values, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenset_preserves_weights_clamping_and_stage() {
        let result = calculate(
            preset("tenset").unwrap(),
            BTreeMap::from([
                ("vocabulary".into(), Decimal::from(16000)),
                ("kanji".into(), Decimal::from(1068)),
                ("grammar".into(), Decimal::from(50)),
            ]),
            true,
        )
        .unwrap();
        assert_eq!(result.percentage, Decimal::from(91));
        assert_eq!(result.stage.stage, 31);
        assert_eq!(result.metrics["vocabulary"].current, Decimal::from(15000));
    }

    #[test]
    fn viiset_accepts_fractional_hours_and_requires_values() {
        let preset = preset("viiset").unwrap();
        assert!(calculate(preset, BTreeMap::new(), true).is_err());
        let result = calculate(
            preset,
            BTreeMap::from([
                ("vocabulary".into(), Decimal::ZERO),
                ("immersion".into(), Decimal::new(250, 2)),
                ("output".into(), Decimal::new(500, 2)),
                ("grammar".into(), Decimal::ZERO),
            ]),
            true,
        )
        .unwrap();
        assert_eq!(result.percentage, Decimal::new(57, 2));
    }

    #[test]
    fn full_progress_reaches_final_stage() {
        let preset = preset("tenset").unwrap();
        let values = preset
            .metrics
            .iter()
            .map(|m| (m.key.into(), m.target.into()))
            .collect();
        let result = calculate(preset, values, true).unwrap();
        assert_eq!(result.percentage, Decimal::ONE_HUNDRED);
        assert_eq!(result.stage.stage, 34);
    }

    #[test]
    fn viiset_miiru_grammar_uses_ten_percent_grammar_weight() {
        let preset = effective_preset(preset("viiset").unwrap(), true);
        let weight_sum: u16 = preset.metrics.iter().map(|m| u16::from(m.weight)).sum();
        assert_eq!(weight_sum, 100);
        let result = calculate(
            preset,
            BTreeMap::from([
                ("vocabulary".into(), Decimal::ZERO),
                ("immersion".into(), Decimal::ZERO),
                ("output".into(), Decimal::ZERO),
                ("grammar".into(), Decimal::from(50)),
            ]),
            true,
        )
        .unwrap();
        assert_eq!(result.metrics["grammar"].weight, 10);
        assert_eq!(result.metrics["vocabulary"].weight, 42);
        assert_eq!(result.metrics["immersion"].weight, 38);
        assert_eq!(result.metrics["output"].weight, 10);
        assert_eq!(result.percentage, Decimal::new(500, 2));
    }
}
