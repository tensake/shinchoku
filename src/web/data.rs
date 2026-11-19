use chrono::{Days, Utc};

use axum::{
    Form,
    extract::{Path, Query, State},
    response::{IntoResponse, Redirect, Response},
};
use leptos::prelude::*;
use serde::Deserialize;
use uuid::Uuid;

use super::{
    UiResult, charts,
    components::{amount, event_table, heading, icon, shell, totals_table},
    guard,
};
use crate::{
    App,
    api::NewUser,
    auth::{self, Web},
    error::Error,
    learning::{self, Filter, Pagination, SeriesMode, Total},
    progress,
};

#[derive(Deserialize)]
pub struct DashboardQuery {
    metric: Option<String>,
}

pub async fn dashboard(
    State(app): State<App>,
    Web(identity): Web,
    Query(query): Query<DashboardQuery>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let language_filter = || Filter {
        language: Some(user.language.clone()),
        ..Filter::default()
    };
    let metrics = learning::metrics(&app.db, user.id).await?;
    let key = chart_metric(&metrics, query.metric.as_deref());
    let totals = learning::totals(&app.db, user.id, language_filter());
    let series = learning::series(
        &app.db,
        user.id,
        Filter {
            metric: Some(key.to_owned()),
            ..language_filter()
        },
        SeriesMode::Change,
    );
    let page = learning::list_events(
        &app.db,
        user.id,
        language_filter(),
        Pagination {
            max: Some(8),
            offset: None,
        },
    );
    let (totals, series, page) = tokio::try_join!(totals, series, page)?;
    let japanese = if user.language == "ja" {
        Some(progress::from_totals(
            &totals,
            progress::preset(&user.progress_preset)?,
        )?)
    } else {
        None
    };
    let cards = ["vocabulary", "kanji", "watch_time", "study_time"]
        .into_iter()
        .zip(["book-open", "layers", "clock", "activity"])
        .filter_map(|(key, icon)| {
            totals
                .iter()
                .find(|total| total.key == key)
                .map(|total| (total, icon))
        })
        .map(|(total, symbol)| stat_card(total, symbol))
        .collect_view();
    let metric_options = metric_options(&metrics, Some(key));
    let activity_label = if series.metric.unit == "percentage" {
        "Last 7 days in UTC, change in percentage points"
    } else {
        "Last 7 days in UTC, net change"
    };
    let hint = if page.logs.is_empty() {
        Some(
            view! { <div class="empty"><p>"Connect a learning source to start recording activity."</p>
            <a class="button" href="/docs/api">{icon("book-open")}"Read the API guide"</a></div> },
        )
    } else {
        None
    };
    let logs = (!page.logs.is_empty()).then(|| event_table(page.logs, &totals));
    let progress_card = japanese.map(|progress| {
        let current = progress.percentage.normalize().to_string();
        view! {
            <section class="panel progress-card">
                <div class="section-heading"><div><h2>"Japanese progress"</h2><p>{format!("{} preset", user.progress_preset)}</p></div>{icon("chart-line")}</div>
                <p class="progress-number">{format!("{current}%")}</p>
                <progress max="100" value=current aria-label="Japanese progress"></progress>
                <h3>{progress.stage.title().to_owned()}</h3>
                <p class="muted">{format!("Stage {} of 34", progress.stage.stage)}</p>
                <p class="stage-description">{progress.stage.description().to_owned()}</p>
                <a href="/settings/profile">"Progress preferences"{icon("arrow-right")}</a>
            </section>
        }
    });
    let body = view! {
        {heading("Learning dashboard", &format!("Totals and recent activity for {}", user.language))}
        <section class="quick-stats" aria-label="Quick stats">{cards}</section>
        <div class="insights">
            <section class="panel chart-card">
                <div class="section-heading">
                    <div><h2>"Daily activity"</h2><p>{activity_label}</p></div>
                    <form class="chart-filter" method="get" action="/" data-auto-submit="">
                        <label><span class="visually-hidden">"Daily activity metric"</span><select name="metric">{metric_options}</select></label>
                        <noscript><button class="button" type="submit">"Update chart"</button></noscript>
                    </form>
                </div>
                {charts::activity(series)}
            </section>
            {progress_card}
        </div>
        <section class="panel">
            <div class="section-heading"><h2>"Recent activity"</h2><a href="/data">"View learning data"{icon("arrow-right")}</a></div>
            {hint}{logs}
        </section>
    };
    Ok(shell(&user, "dashboard", "Dashboard", body).into_response())
}

fn stat_card(total: &Total, symbol: &'static str) -> impl IntoView {
    view! {
        <article class="panel stat-card">
            <div>{icon(symbol)}<h2>{total.label.clone()}</h2></div>
            <p>{amount(total.value, &total.unit)}</p>
        </article>
    }
}

fn chart_metric<'a>(metrics: &'a [learning::Metric], selected: Option<&str>) -> &'a str {
    metrics
        .iter()
        .find(|metric| Some(metric.key.as_str()) == selected)
        .map_or("vocabulary", |metric| metric.key.as_str())
}

fn metric_options(metrics: &[learning::Metric], selected: Option<&str>) -> impl IntoView + use<> {
    metrics.iter().map(|metric| view! {
        <option selected=selected == Some(metric.key.as_str()) value=metric.key.clone()>{metric.label.clone()}</option>
    }).collect_view()
}

const HISTORY_RANGES: [u64; 5] = [7, 30, 90, 180, 365];

#[derive(Deserialize)]
pub struct OverviewQuery {
    target: Option<rust_decimal::Decimal>,
    chart_metric: Option<String>,
    days: Option<u64>,
    metric: Option<String>,
    source: Option<String>,
    language: Option<String>,
    from: Option<String>,
    to: Option<String>,
    offset: Option<i64>,
}

fn nonempty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

impl OverviewQuery {
    fn filter(&self) -> Result<Filter, Error> {
        fn date(value: &Option<String>) -> Result<Option<chrono::NaiveDate>, Error> {
            value
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(|value| {
                    value
                        .parse()
                        .map_err(|_| Error::bad("Use dates in YYYY-MM-DD format"))
                })
                .transpose()
        }
        Ok(Filter {
            metric: nonempty(self.metric.clone()),
            source: nonempty(self.source.clone()),
            language: nonempty(self.language.clone()),
            from: date(&self.from)?,
            to: date(&self.to)?,
        })
    }

    fn link(&self, offset: i64) -> String {
        // Called after filter validation. Values contain only URL-safe characters.
        [
            ("chart_metric", self.chart_metric.as_deref()),
            ("metric", self.metric.as_deref()),
            ("source", self.source.as_deref()),
            ("language", self.language.as_deref()),
            ("from", self.from.as_deref()),
            ("to", self.to.as_deref()),
        ]
        .into_iter()
        .filter_map(|(key, value)| Some(format!("&{key}={}", value?)))
        .fold(
            format!("/data?offset={offset}&days={}", self.days.unwrap_or(90)),
            |url, pair| url + &pair,
        )
    }
}

pub async fn overview(
    State(app): State<App>,
    Web(identity): Web,
    Query(mut query): Query<OverviewQuery>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let totals = learning::totals(&app.db, user.id, query.filter()?);
    let logs = learning::list_events(
        &app.db,
        user.id,
        query.filter()?,
        Pagination {
            max: None,
            offset: query.offset,
        },
    );
    let metrics = learning::metrics(&app.db, user.id);
    let (totals, logs, metrics) = tokio::try_join!(totals, logs, metrics)?;
    let key = chart_metric(&metrics, query.chart_metric.as_deref());
    let days = query
        .days
        .filter(|days| HISTORY_RANGES.contains(days))
        .unwrap_or(90);
    let to = Utc::now()
        .date_naive()
        .succ_opt()
        .expect("today is representable");
    let series = learning::series(
        &app.db,
        user.id,
        Filter {
            metric: Some(key.to_owned()),
            language: Some(user.language.clone()),
            from: to.checked_sub_days(Days::new(days)),
            to: Some(to),
            ..Filter::default()
        },
        SeriesMode::Running,
    )
    .await?;
    query.chart_metric = Some(key.to_owned());
    query.days = Some(days);
    let history_metrics = metric_options(&metrics, Some(key));
    let event_metrics = metric_options(&metrics, query.metric.as_deref());
    let ranges = HISTORY_RANGES
        .into_iter()
        .map(|range| {
            view! {
                <option value=range selected=range == days>{format!("{range} days")}</option>
            }
        })
        .collect_view();
    let history_label = format!("{} for {} (UTC)", series.metric.label, user.language);
    let offset = logs.offset;
    let previous = (offset > 0).then(|| query.link((offset - logs.max).max(0)));
    let next = logs.next_offset.map(|next| query.link(next));
    let has_encrypted = crate::private_logs::has_entries(&app.db, user.id).await?;
    let encrypted = (user.private_logs_enabled || has_encrypted)
        .then(|| super::private_logs::encrypted_entries(None, &user));
    let listing = event_table(logs.logs, &totals);
    let forecasts =
        super::forecast::panel(&app.db, user.id, &user.language, key, query.target).await?;
    let body = view! {
        {heading("Learning data", "Browse your metrics and the events that contribute to them.")}
        <section class="panel chart-card">
            <div class="section-heading">
                <div><h2>"Progress over time"</h2><p>{history_label}</p></div>
                <form class="chart-filter" method="get" action="/data" data-auto-submit="">
                    <label><span class="visually-hidden">"Progress metric"</span><select name="chart_metric">{history_metrics}</select></label>
                    <label><span class="visually-hidden">"Progress range"</span><select name="days">{ranges}</select></label>
                    <input type="hidden" name="metric" value=query.metric.clone().unwrap_or_default() />
                    <input type="hidden" name="source" value=query.source.clone().unwrap_or_default() />
                    <input type="hidden" name="language" value=query.language.clone().unwrap_or_default() />
                    <input type="hidden" name="from" value=query.from.clone().unwrap_or_default() />
                    <input type="hidden" name="to" value=query.to.clone().unwrap_or_default() />
                    <noscript><button class="button" type="submit">"Update chart"</button></noscript>
                </form>
            </div>
            {charts::history(series)}
        </section>
        {forecasts}
        <section class="panel padded">
            <form class="filter-grid" method="get" action="/data">
                <input type="hidden" name="chart_metric" value=key.to_owned() />
                <input type="hidden" name="days" value=days />
                <label>"Metric"<select name="metric"><option value="">"All metrics"</option>{event_metrics}</select></label>
                <label>"Source"<input name="source" placeholder="anki" value=query.source.unwrap_or_default() maxlength="64" /></label>
                <label>"Language"<input name="language" placeholder="ja" value=query.language.unwrap_or_default() maxlength="35" /></label>
                <label>"From (UTC)"<input type="date" name="from" value=query.from.unwrap_or_default() /></label>
                <label>"Before (UTC)"<input type="date" name="to" value=query.to.unwrap_or_default() /></label>
                <button class="button" type="submit">"Filter"</button>
            </form>
        </section>
        <section class="panel">
            <div class="section-heading"><h2>"Metric totals"</h2></div>
            {totals_table(totals)}
        </section>
        <section class="panel">
            <div class="section-heading"><h2>"Event log"</h2></div>
            {listing}
            {(previous.is_some() || next.is_some()).then(|| view! {
                <nav class="pagination" aria-label="Event log pages">
                    {previous.map(|url| view! { <a class="button" href=url>{icon("chevron-left")}"Previous"</a> })}
                    {next.map(|url| view! { <a class="button" href=url>"Next"{icon("chevron-right")}</a> })}
                </nav>
            })}
        </section>
        {encrypted}
    };
    Ok(shell(&user, "data", "Learning data", body).into_response())
}

pub async fn admin(
    State(app): State<App>,
    Web(identity): Web,
    Query(pagination): Query<Pagination>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    identity.admin()?;
    let (max, offset) = pagination.bounds()?;
    let mut users = auth::profiles(&app, max + 1, offset).await?;
    let more = users.len() > max as usize;
    users.truncate(max as usize);
    let rows = users.into_iter().map(|user| view! {
        <tr>
            <th scope="row"><a href=format!("/admin/{}", user.id)>{user.display_name}</a></th>
            <td><code>{user.username}</code></td>
            <td>{if user.is_admin { "Administrator" } else { "Learner" }}</td>
            <td>{if user.must_change_password { "Setup pending" } else { "Active" }}</td>
        </tr>
    }).collect_view();
    let body = view! {
        {heading("Administration", "Manage user accounts and view their learning totals.")}
        <section class="panel">
            <div class="section-heading"><h2>"Users"</h2></div>
            <div class="table-wrap"><table>
                <thead><tr><th>"Name"</th><th>"Username"</th><th>"Role"</th><th>"Status"</th></tr></thead>
                <tbody>{rows}</tbody>
            </table></div>
            {(offset > 0 || more).then(|| view! {
                <nav class="pagination" aria-label="User pages">
                    {(offset > 0).then(|| view! { <a class="button" href=format!("/admin?max={max}&offset={}", (offset - max).max(0))>"Previous"</a> })}
                    {more.then(|| view! { <a class="button" href=format!("/admin?max={max}&offset={}", offset + max)>"Next"</a> })}
                </nav>
            })}
        </section>
        <section class="panel">
            <div class="section-heading"><div><h2>"Add user"</h2><p>"The user will choose a new password the first time they sign in."</p></div></div>
            <form class="padded filter-grid" action="/admin" method="post" autocomplete="off">
                <label>"Username"<input name="username" pattern="[a-z0-9_-]{3,40}" required /></label>
                <label>"Display name"<input name="display_name" maxlength="80" required /></label>
                <label>"Temporary password"<input name="password" type="password" autocomplete="new-password" minlength="12" maxlength="1024" required /></label>
                <button class="button primary" type="submit">{icon("plus")}"Add user"</button>
            </form>
        </section>
    };
    Ok(shell(&identity.user, "admin", "Administration", body).into_response())
}

pub async fn new_user(
    State(app): State<App>,
    Web(identity): Web,
    Form(user): Form<NewUser>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    identity.admin()?;
    let user =
        auth::create_account(&app, &user.username, &user.display_name, user.password).await?;
    Ok(Redirect::to(&format!("/admin/{}", user.id)).into_response())
}

pub async fn admin_user(
    State(app): State<App>,
    Web(identity): Web,
    Path(id): Path<Uuid>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    identity.admin()?;
    let profile = auth::profile(&app, id).await?;
    let totals = learning::totals(&app.db, id, Filter::default()).await?;
    let page = learning::list_events(
        &app.db,
        id,
        Filter::default(),
        Pagination {
            max: Some(10),
            offset: None,
        },
    )
    .await?;
    let list = event_table(page.logs, &totals);
    let body = view! {
        <a class="back-link" href="/admin">{icon("chevron-left")}"All users"</a>
        {heading(&profile.display_name, &format!("Account {} ({})", profile.username, profile.id))}
        <section class="panel"><div class="section-heading"><h2>"Learning totals across all languages"</h2></div>{totals_table(totals)}</section>
        <section class="panel"><div class="section-heading"><h2>"Recent activity"</h2></div>{list}</section>
        {(!profile.is_admin).then(|| view! {
            <section class="panel padded">
                <details class="danger"><summary>"Delete account"</summary>
                    <p>"This permanently deletes the account, its metrics, and its events."</p>
                    <form method="post" action=format!("/admin/{id}/delete")>
                        <label>"Type the username to confirm"<input name="username" required /></label>
                        <button class="button danger-button" type="submit">"Permanently delete account"</button>
                    </form>
                </details>
            </section>
        })}
    };
    Ok(shell(&identity.user, "admin", "Administration", body).into_response())
}

#[derive(Deserialize)]
pub struct ConfirmDelete {
    username: String,
}

pub async fn delete_user(
    State(app): State<App>,
    Web(identity): Web,
    Path(id): Path<Uuid>,
    Form(form): Form<ConfirmDelete>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    identity.admin()?;
    let profile = auth::profile(&app, id).await?;
    if form.username != profile.username {
        return Err(Error::bad("The username did not match").into());
    }
    auth::delete_account(&app, id).await?;
    Ok(Redirect::to("/admin").into_response())
}
