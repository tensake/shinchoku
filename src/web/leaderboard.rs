use axum::{
    Form,
    extract::{Query, State},
    response::{IntoResponse, Redirect, Response},
};
use leptos::prelude::*;
use serde::Deserialize;

use super::{
    UiResult,
    components::{heading, shell},
    guard,
};
use crate::{
    App,
    auth::Web,
    reports::{self, Period},
};

pub async fn page(
    State(app): State<App>,
    Web(identity): Web,
    Query(query): Query<reports::Query>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let period = query.period.name();
    let board = reports::board(&app.db, user.id, &user.language, query).await?;
    let unit = board
        .metrics
        .iter()
        .find(|metric| metric.key == board.metric)
        .map_or("count".to_owned(), |metric| metric.unit.clone());
    let metric_options = board.metrics.into_iter().map(|metric| {
        let selected = board.metric == metric.key;
        view! { <option value=metric.key selected=selected>{format!("{} ({})", metric.label, metric.unit)}</option> }
    }).collect_view();
    let periods = [
        (Period::Day, "Daily"),
        (Period::Month, "Monthly"),
        (Period::Year, "Yearly"),
    ];
    let empty = board.rows.is_empty();
    let rows = board
        .rows
        .into_iter()
        .map(|row| {
            let amount = match unit.as_str() {
                "hours" => format!("{:.2} h", row.amount),
                "percentage" => format!("{:.1}%", row.amount),
                _ => format!("{:.0}", row.amount),
            };
            view! { <tr><td>{row.place}</td><th scope="row">{row.name}</th><td>{amount}</td></tr> }
        })
        .collect_view();
    let selected_metric = board.metric;
    let body = view! {
        {heading("Leaderboard", "Compare activity shared by learners on this server. Periods start at midnight UTC.")}
        <section class="panel leaderboard">
            <div class="section-heading leaderboard-heading">
                <div><h2>"Rankings"</h2><p id="ranking-period">{format!("{} to {} · {}", board.since, board.through, user.language)}</p></div>
                <div class="leaderboard-controls">
            <form class="filter-grid" action="/leaderboard" data-auto-submit="" data-live-filter="ranking-period rankings">

                <label>"Period"<select name="period">
                    {periods.into_iter().map(|(p, label)| view! { <option value=p.name() selected=p.name()==period>{label}</option> }).collect_view()}
                </select></label>
                <label>"Metric"<select name="metric">{metric_options}</select></label>
                <button class="button" type="submit" data-filter-submit="">"Show rankings"</button>
            </form>
            <details class="leaderboard-participation">
                <summary class="button">"Participation"</summary>
                <form class="stack" method="post" action="/leaderboard">
                    <input type="hidden" name="period" value=period />
                    <input type="hidden" name="metric" value=selected_metric />
                    <label class="checkbox"><input type="checkbox" name="enabled" value="true" checked=board.participating />"Include my activity"</label>
                    <p class="muted">"Joining shares your display name and metric totals for ranking periods, including existing activity in those periods."</p>
                    <button type="submit" class="button">"Save preference"</button>
                </form>
            </details>
                </div>
            </div>
            <div id="rankings">
            {empty.then(|| view! { <p class="empty">"No shared activity for this period and metric."</p> })}
            <div class="table-wrap"><table>
                <thead><tr><th>"Rank"</th><th>"Learner"</th><th>"Amount"</th></tr></thead><tbody>{rows}</tbody>
            </table></div>
            </div>
        </section>
    };
    Ok(shell(&user, "leaderboard", "Leaderboard", body).into_response())
}

#[derive(Deserialize)]
pub struct Participation {
    #[serde(default)]
    enabled: bool,
    period: Option<Period>,
    metric: Option<String>,
}

pub async fn update(
    State(app): State<App>,
    Web(identity): Web,
    Form(form): Form<Participation>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    reports::participate(&app.db, identity.user.id, form.enabled).await?;
    let filters: Vec<_> = [
        ("period", form.period.map(Period::name)),
        ("metric", form.metric.as_deref()),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value?)))
    .collect();
    let location = if filters.is_empty() {
        "/leaderboard".to_owned()
    } else {
        let query = serde_urlencoded::to_string(filters).map_err(crate::error::Error::internal)?;
        format!("/leaderboard?{query}")
    };
    Ok(Redirect::to(&location).into_response())
}
