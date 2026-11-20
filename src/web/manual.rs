use aikyatchi::{
    Button, ButtonType, ButtonVariant, Field, Link, Notice, PickerItem, Section, SegmentedPicker,
    Tone,
};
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

use super::components::{icon, icon_any};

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
    message: Option<String>,
) -> impl IntoView + use<> {
    let options = metric_picker(metrics, &entry.metric);
    let selected_mode = if entry.mode == EntryMode::Checkpoint {
        "checkpoint"
    } else {
        "addition"
    };
    let mode_items = vec![
        PickerItem::new("checkpoint", "Set total"),
        PickerItem::new("addition", "Add activity"),
    ];
    let ManualEntry {
        request_id,
        amount,
        language,
        occurred_at,
        note,
        ..
    } = entry;
    view! {
        <Section class="manual-entry">
            <div id="add-entry" class="ak-stack">
                <header class="manual-entry-heading">
                    <div>
                        <h2 id="manual-entry-heading">"Add a learning entry"</h2>
                        <p class="muted">"Record a count, duration, or percentage snapshot for any of your metrics."</p>
                    </div>
                    <Link href="#entries">"Browse entries"</Link>
                </header>
                {message.map(|message| view! { <Notice tone=Tone::Danger announce=true>{message}</Notice> })}
                <form class="ak-stack entry-form" method="post" action="/entries">
                    <input type="hidden" name="request_id" value=request_id.to_string() />
                    {options}
                    <div class="entry-fields">
                        <Field label="Amount">
                            <input class="ak-input" name="amount" type="number" step="any" min="0" required value=amount />
                        </Field>
                        <Field label="Date and time (UTC)">
                            <input class="ak-input" name="occurred_at" type="datetime-local" min="1970-01-01T00:00"
                                max="9999-12-31T23:59" required value=occurred_at />
                        </Field>
                    </div>
                    <div class="ak-stack entry-picker-group">
                        <SegmentedPicker name="mode" label="Entry type" show_label=true
                            items=mode_items selected=selected_mode.to_owned() />
                        <small class="muted">"Set total records a checkpoint. Add activity increases the total. Percentage metrics always record snapshots."</small>
                    </div>
                    <details class="entry-details">
                        <summary>"Language and note"</summary>
                        <div class="ak-stack entry-details-fields">
                            <Field label="Language tag">
                                <input class="ak-input" name="language" maxlength="35" value=language required />
                            </Field>
                            <Field label="Note (optional)">
                                <textarea class="ak-input" name="note" maxlength="500" rows="2">{note}</textarea>
                            </Field>
                        </div>
                    </details>
                    <div>
                        <Button variant=ButtonVariant::Primary kind=ButtonType::Submit icon=|| icon("plus")>"Add entry"</Button>
                    </div>
                </form>
            </div>
        </Section>
    }
}

pub fn metric_picker(metrics: &[Metric], selected: &str) -> impl IntoView + use<> {
    let items: Vec<PickerItem> = metrics
        .iter()
        .map(|metric| {
            let icon_fn: fn() -> AnyView = match metric.key.as_str() {
                "vocabulary" | "read_time" => || icon_any("book-open"),
                "kanji" => || icon_any("layers"),
                "grammar" => || icon_any("chart-line"),
                "write_time" => || icon_any("square-pen"),
                _ if metric.unit == "hours" => || icon_any("clock"),
                _ => || icon_any("activity"),
            };
            let mut item = PickerItem::new(metric.key.clone(), metric.label.clone());
            item.icon = Some(icon_fn);
            item
        })
        .collect();
    view! {
        <SegmentedPicker name="metric" label="Metric" show_label=true required=true
            items=items selected=selected.to_owned() />
    }
}
