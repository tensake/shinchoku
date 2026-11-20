use chrono::{NaiveDateTime, Utc};
use leptos::prelude::*;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    auth::Profile,
    error::{Error, Result},
    learning::{Metric, NewEvent},
};

use super::components::icon;

#[derive(Deserialize)]
pub struct ManualEntry {
    request_id: Uuid,
    metric: String,
    amount: String,
    language: String,
    occurred_at: String,
    note: String,
    #[serde(default)]
    mode: EntryMode,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum EntryMode {
    #[default]
    Checkpoint,
    Addition,
}

impl ManualEntry {
    pub fn new(user: &Profile) -> Self {
        Self {
            request_id: Uuid::new_v4(),
            metric: "vocabulary".into(),
            amount: String::new(),
            language: user.language.clone(),
            occurred_at: Utc::now().format("%Y-%m-%dT%H:%M").to_string(),
            note: String::new(),
            mode: EntryMode::Checkpoint,
        }
    }

    pub fn event(&self) -> Result<NewEvent> {
        let amount = Decimal::from_str_exact(self.amount.trim())
            .map_err(|_| Error::bad("Enter a valid number for the amount"))?;
        let at = NaiveDateTime::parse_from_str(&self.occurred_at, "%Y-%m-%dT%H:%M")
            .map_err(|_| Error::bad("Enter the date and time in UTC"))?;
        let note = self.note.trim();
        if note.chars().count() > 500 {
            return Err(Error::bad("Keep the note to 500 characters or fewer"));
        }
        let mut metadata = json!({});
        if !note.is_empty() {
            metadata["note"] = Value::String(note.to_owned());
        }
        if self.mode == EntryMode::Checkpoint {
            metadata["checkpoint"] = Value::Bool(true);
        }
        Ok(NewEvent {
            metric: self.metric.clone(),
            metric_unit: None,
            metric_label: None,
            amount,
            source: "manual".into(),
            language: Some(self.language.trim().to_owned()),
            occurred_at: Some(at.and_utc()),
            external_id: Some(self.request_id.to_string()),
            metadata,
        })
    }
}

pub fn form(
    metrics: &[Metric],
    entry: ManualEntry,
    message: Option<&str>,
) -> impl IntoView + use<> {
    let options = metric_picker(metrics, &entry.metric);
    let is_checkpoint = entry.mode == EntryMode::Checkpoint;
    view! {
        <section id="add-entry" class="manual-entry panel padded" aria-labelledby="manual-entry-heading">
            <header class="manual-entry-heading">
                <h3 id="manual-entry-heading">"Add a learning entry"</h3>
                <a href="#entries">"Browse entries"</a>
            </header>
            <p class="muted">"Record a count, duration, or percentage snapshot for any of your metrics."</p>
            {message.map(|message| view! { <p class="notice error" role="alert">{message.to_owned()}</p> })}
            <form class="stack entry-form" method="post" action="/entries">
                <input type="hidden" name="request_id" value=entry.request_id.to_string() />
                {options}
                <div class="entry-fields">
                <label>"Amount"<input name="amount" type="number" step="any" min="0" required value=entry.amount /></label>
                <label>"Date and time (UTC)"<input name="occurred_at" type="datetime-local" min="1970-01-01T00:00"
                    max="9999-12-31T23:59" required value=entry.occurred_at /></label>
                </div>
                <fieldset class="entry-picker"><legend>"Entry type"</legend>
                    <div class="entry-kinds">
                        <label><input type="radio" name="mode" value="checkpoint" checked=is_checkpoint />"Set total"</label>
                        <label><input type="radio" name="mode" value="addition" checked=!is_checkpoint />"Add activity"</label>
                    </div>
                    <small>"Set total records a checkpoint. Add activity increases the total. Percentage metrics always record snapshots."</small>
                </fieldset>
                <details class="entry-details">
                    <summary>"Language and note"</summary>
                    <label>"Language tag"<input name="language" maxlength="35" value=entry.language required /></label>
                    <label>"Note (optional)"<textarea name="note" maxlength="500" rows="2">{entry.note}</textarea></label>
                </details>
                <button class="button primary" type="submit">{icon("plus")}"Add entry"</button>
            </form>
        </section>
    }
}

pub fn metric_picker(metrics: &[Metric], selected: &str) -> impl IntoView + use<> {
    let options = metrics.iter().map(|metric| {
        let symbol = match metric.key.as_str() {
            "vocabulary" | "read_time" => "book-open",
            "kanji" => "layers",
            "grammar" => "chart-line",
            "write_time" => "square-pen",
            _ if metric.unit == "hours" => "clock",
            _ => "activity",
        };
        let unit = match metric.unit.as_str() {
            "hours" => "Hours",
            "percentage" => "Percent",
            _ => "Count",
        };
        view! {
            <label>
                <input type="radio" name="metric" required checked=metric.key == selected value=metric.key.clone() />
                {icon(symbol)}<span>{metric.label.clone()}<small>{unit}</small></span>
            </label>
        }
    }).collect_view();
    view! { <fieldset class="entry-picker"><legend>"Metric"</legend><div class="metric-options">{options}</div></fieldset> }
}
