use aikyatchi::{
    Button, ButtonType, ButtonVariant, EmptyState, Field, Markdown, Notice, Section, Tone,
};
use axum::{
    Form as AxumForm,
    extract::{Path, State},
    response::{IntoResponse, Redirect, Response},
};
use chrono::Utc;
use leptos::prelude::*;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    App,
    auth::{Profile, Web},
    learning::{self, Metric},
    schedules::{self, Form, ORDINALS, Pattern, Schedule, WEEKDAYS},
};

use super::{
    UiResult,
    components::{heading, icon, shell},
    guard,
};

const WEEKDAY_FIELDS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

fn form_values(user: &Profile, schedule: Option<&Schedule>) -> Form {
    let recurrence = schedule.map(|s| s.recurrence.0);
    let pattern = recurrence.map_or(Pattern::Daily, |value| value.pattern);
    let weekdays = match pattern {
        Pattern::Weekly { weekdays } => weekdays,
        _ => 0,
    };
    let month_day = match pattern {
        Pattern::MonthlyDay { day } => day,
        _ => 1,
    };
    let (ordinal, weekday) = match pattern {
        Pattern::MonthlyWeekday { ordinal, weekday } => (ordinal, weekday),
        _ => (0, 4),
    };
    let selected = |i: u32| Some(weekdays & (1 << i) != 0);
    Form {
        request_id: schedule.map_or_else(Uuid::new_v4, |s| s.id),
        metric: schedule.map_or_else(|| "read_time".into(), |s| s.metric.clone()),
        amount: schedule.map_or_else(String::new, |s| s.amount.normalize().to_string()),
        language: schedule.map_or_else(|| user.language.clone(), |s| s.language.clone()),
        note: schedule.map_or_else(String::new, |s| s.note.clone()),
        start_date: schedule.map_or_else(
            || Utc::now().date_naive().to_string(),
            |s| s.start_date.to_string(),
        ),
        local_time: schedule.map_or_else(
            || "20:00".into(),
            |s| s.local_time.format("%H:%M").to_string(),
        ),
        timezone: schedule.map_or_else(|| "UTC".into(), |s| s.timezone.clone()),
        interval: recurrence.map_or(1, |value| value.interval),
        pattern: pattern.key().into(),
        month_day: Some(month_day),
        ordinal: Some(ordinal),
        weekday: Some(weekday),
        mon: selected(0),
        tue: selected(1),
        wed: selected(2),
        thu: selected(3),
        fri: selected(4),
        sat: selected(5),
        sun: selected(6),
    }
}

fn editor(
    metrics: &[Metric],
    values: Form,
    edit: Option<Uuid>,
    fresh: bool,
) -> impl IntoView + use<> {
    let action = edit.map_or_else(
        || "/entries/schedules".to_owned(),
        |id| format!("/entries/schedules/{id}"),
    );
    let options = metrics.iter().map(|metric| {
        let unit = match metric.unit.as_str() {
            "hours" => "hours",
            "percentage" => "percent",
            _ => "count",
        };
        view! {
            <option value=metric.key.clone() selected=metric.key == values.metric>{format!("{} ({unit})", metric.label)}</option>
        }
    }).collect_view();
    let patterns = [
        ("daily", "Daily"),
        ("weekly", "Weekly on selected days"),
        ("monthly_day", "Monthly by date"),
        ("monthly_weekday", "Monthly by weekday"),
    ]
    .into_iter()
    .map(|(key, label)| {
        view! {
            <option value=key selected=key == values.pattern>{label}</option>
        }
    })
    .collect_view();
    let days = [
        values.mon, values.tue, values.wed, values.thu, values.fri, values.sat, values.sun,
    ];
    let weekdays = WEEKDAYS.into_iter().zip(WEEKDAY_FIELDS).zip(days).map(|((day, field), checked)| view! {
        <label class="inline-check"><input type="checkbox" name=field value="true" checked=checked.unwrap_or(false) />{day}</label>
    }).collect_view();
    let month_weeks = ORDINALS
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            view! {
                <option value=i selected=values.ordinal == Some(i as u32)>{label}</option>
            }
        })
        .collect_view();
    let month_weekdays = WEEKDAYS
        .into_iter()
        .enumerate()
        .map(|(i, label)| {
            view! {
                <option value=i selected=values.weekday == Some(i as u32)>{label}</option>
            }
        })
        .collect_view();
    let unit = match values.pattern.as_str() {
        "daily" => "days",
        "weekly" => "weeks",
        _ => "months",
    };
    let title = if edit.is_some() {
        "Edit metric schedule"
    } else {
        "New metric schedule"
    };
    view! {
        <form class="ak-stack schedule-form" method="post" action=action data-schedule-form="" aria-label=title>
            <input type="hidden" name="request_id" value=values.request_id.to_string() />
            <div class="entry-fields">
                <Field label="Metric"><select class="ak-input" name="metric" required>{options}</select></Field>
                <Field label="Amount"><input class="ak-input" name="amount" type="number" inputmode="decimal" min="0"
                    step="any" value=values.amount required /></Field>
            </div>
            <div class="entry-fields">
                <Field label="Repeats"><select class="ak-input" name="pattern" required>{patterns}</select></Field>
                <Field label="Repeat every">
                    <span class="schedule-interval"><input class="ak-input" name="interval" type="number" min="1" max="12"
                        value=values.interval required /><span data-schedule-interval-unit="">{unit}</span></span>
                </Field>
            </div>
            <fieldset class="schedule-options" data-schedule-option="weekly">
                <legend>"On these weekdays"</legend>
                <div class="schedule-weekdays">{weekdays}</div>
            </fieldset>
            <fieldset class="schedule-options" data-schedule-option="monthly_day">
                <legend>"Monthly date"</legend>
                <Field label="Day of the month"><input class="ak-input" name="month_day" type="number" min="1" max="31"
                    value=values.month_day.unwrap_or(1) required /></Field>
            </fieldset>
            <fieldset class="schedule-options" data-schedule-option="monthly_weekday">
                <legend>"Monthly weekday"</legend>
                <div class="entry-fields">
                    <Field label="Which weekday"><select class="ak-input" name="ordinal">{month_weeks}</select></Field>
                    <Field label="Day"><select class="ak-input" name="weekday">{month_weekdays}</select></Field>
                </div>
            </fieldset>
            <div class="entry-fields">
                <Field label="Start date"><input class="ak-input" name="start_date" type="date"
                    min="1970-01-01" max="9999-12-31" value=values.start_date required /></Field>
                <Field label="Local time"><input class="ak-input" name="local_time" type="time" value=values.local_time required /></Field>
                <Field label="Time zone"><input class="ak-input" name="timezone" type="text" maxlength="64"
                    value=values.timezone data-default-timezone=fresh.then_some("") spellcheck="false" required /></Field>
            </div>
            <details class="entry-details">
                <summary>"Language and note"</summary>
                <Field label="Language tag"><input class="ak-input" name="language" maxlength="35" value=values.language required /></Field>
                <Field label="Note (optional)"><textarea class="ak-input" name="note" maxlength="500" rows="2">{values.note}</textarea></Field>
            </details>
            <Button kind=ButtonType::Submit variant=ButtonVariant::Primary>
                {if edit.is_some() { "Save changes" } else { "Create schedule" }}
            </Button>
        </form>
    }
}

pub fn panel(
    user: &Profile,
    metrics: &[Metric],
    schedules: Vec<Schedule>,
) -> impl IntoView + use<> {
    let private = user.private_logs_enabled;
    let create_form = (!private).then(|| editor(metrics, form_values(user, None), None, true));
    let empty = schedules.is_empty();
    let cards = schedules.into_iter().map(|schedule| {
        let id = schedule.id;
        let enabled = schedule.enabled;
        let metric = metrics.iter().find(|metric| metric.key == schedule.metric);
        let label = metric.map_or_else(|| schedule.metric.clone(), |metric| metric.label.clone());
        let amount = super::components::amount(Some(schedule.amount), metric.map_or("count", |m| m.unit.as_str()));
        let pattern = schedule.recurrence.0.description();
        let local = format!("{} at {} ({})", pattern, schedule.local_time.format("%H:%M"), schedule.timezone);
        let state_action = format!("/entries/schedules/{id}/state");
        let edit_form = (!private).then(|| editor(metrics, form_values(user, Some(&schedule)), Some(id), false));
        view! {
            <li class="schedule-item">
                <div class="schedule-item-heading">
                    <div><h4>{label}" · "{amount}</h4><p class="muted">{local}</p></div>
                    {if enabled {
                        view! { <small>"Next run "<time datetime=schedule.next_run.to_rfc3339()>
                            {schedule.next_run.format("%d %b %Y, %H:%M UTC").to_string()}
                        </time></small> }.into_any()
                    } else {
                        view! { <small>"Paused"</small> }.into_any()
                    }}
                </div>
                <div class="schedule-actions">
                    {(!private).then(|| view! {
                        <form action=state_action.clone() method="post">
                            <button class="ak-button" data-variant="outline" type="submit" name="action" value=if enabled { "pause" } else { "resume" }>
                                {if enabled { "Pause" } else { "Resume" }}
                            </button>
                        </form>
                    })}
                    <details>
                        <summary>"Delete"</summary>
                        <form action=format!("/entries/schedules/{id}/state") method="post">
                            <button class="ak-button" data-variant="danger" type="submit" name="action" value="delete">"Delete schedule"</button>
                        </form>
                    </details>
                </div>
                {edit_form.map(|form| view! {
                    <details class="schedule-editor"><summary>"Edit schedule"</summary>{form}</details>
                })}
            </li>
        }
    }).collect_view();
    view! {
        <Section class="metric-schedules">
            <div class="section-heading"><div>
                <h3 id="metric-schedules">"Metric schedules"</h3>
                <p>"Automatically add entries on a recurring calendar schedule."</p>
            </div></div>
            {private.then(|| view! {
                <Markdown source="> [!NOTE]\n> Private logs are enabled. Schedules are paused until you resume them after turning off private logs." />
            })}
            {(!private && empty).then(|| view! { <EmptyState title="No schedules yet." /> })}
            <ul class="schedule-list">{cards}</ul>
            {create_form.map(|form| view! {
                <details class="schedule-editor new-schedule">
                    <summary>{icon("plus")}"New schedule"</summary>
                    {form}
                </details>
            })}
            <script type="module" src="/assets/learning-tools.js"></script>
        </Section>
    }
}

pub async fn create(
    State(app): State<App>,
    Web(identity): Web,
    AxumForm(form): AxumForm<Form>,
) -> UiResult<Response> {
    save(app, identity, None, form).await
}

pub async fn edit(
    State(app): State<App>,
    Web(identity): Web,
    Path(id): Path<Uuid>,
    AxumForm(form): AxumForm<Form>,
) -> UiResult<Response> {
    save(app, identity, Some(id), form).await
}

async fn save(
    app: App,
    identity: Option<crate::auth::Identity>,
    id: Option<Uuid>,
    form: Form,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    match schedules::save(&app.db, identity.user.id, id, &form).await {
        Ok(()) => Ok(Redirect::to("/entries?schedule_saved=true#metric-schedules").into_response()),
        Err(error) if error.status.is_client_error() && !identity.user.private_logs_enabled => {
            let metrics = learning::metrics(&app.db, identity.user.id).await?;
            let content = view! {
                {heading("Metric schedules", "")}
                <Section>
                    <p><a href="/entries#metric-schedules">"Back to schedules"</a></p>
                    <Notice tone=Tone::Danger announce=true>{error.message}</Notice>
                    {editor(&metrics, form, id, false)}
                </Section>
                <script type="module" src="/assets/learning-tools.js"></script>
            };
            Ok((
                error.status,
                shell(&identity.user, "entries", "Metric schedules", content),
            )
                .into_response())
        }
        Err(error) => Err(error.into()),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Pause,
    Resume,
    Delete,
}

#[derive(Deserialize)]
pub struct StateChange {
    action: Action,
}

pub async fn state(
    State(app): State<App>,
    Web(identity): Web,
    Path(id): Path<Uuid>,
    AxumForm(change): AxumForm<StateChange>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user.id;
    let result = match change.action {
        Action::Pause => schedules::set_enabled(&app.db, user, id, false).await,
        Action::Resume => schedules::set_enabled(&app.db, user, id, true).await,
        Action::Delete => schedules::delete(&app.db, user, id).await,
    };
    result?;
    Ok(Redirect::to("/entries?schedule_saved=true#metric-schedules").into_response())
}
