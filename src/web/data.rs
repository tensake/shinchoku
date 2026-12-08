use aikyatchi::{
    Badge, Button, ButtonType, ButtonVariant, Carousel, CarouselArrows, CarouselOptions, Counter,
    CounterOptions, Field, LogEntry, LogOptions, LogView, PickerItem, ProgressBar, Section,
    SegmentedPicker, Table, Tone,
};
use chrono::{Days, Utc};
use rust_decimal::prelude::ToPrimitive;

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
    components::{AnimatedResults, amount, event_table, heading, icon, shell, totals_table},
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
    live: Option<bool>,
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
        let base_preset = progress::preset(&user.progress_preset)?;
        let miiru_grammar = base_preset.key == "viiset"
            && progress::has_miiru_grammar(&app.db, user.id).await?;
        Some(progress::from_totals(
            &totals,
            progress::effective_preset(base_preset, miiru_grammar),
        )?)
    } else {
        None
    };
    let featured = if user.progress_preset == "viiset" {
        ("listen_time", "activity")
    } else {
        ("kanji", "layers")
    };
    let cards = [
        ("vocabulary", "book-open"),
        featured,
        ("watch_time", "clock"),
        ("study_time", "activity"),
    ]
    .into_iter()
    .filter_map(|(key, icon)| {
        totals
            .iter()
            .find(|total| total.key == key)
            .map(|total| (total, icon))
    })
    .map(|(total, symbol)| stat_card(total, symbol).into_any())
    .collect::<Fragment>();
    let stats_options = CarouselOptions {
        max_visible: 4,
        min_item_width: "10rem".into(),
        gap: "var(--ak-space)".into(),
        arrows: CarouselArrows::BottomRight,
        previous_label: "Previous statistics".into(),
        next_label: "Next statistics".into(),
        status_format: "Statistic {first} of {total}".into(),
        ..Default::default()
    };
    let metric_options = metric_options(&metrics, Some(key));
    let activity_label = if series.metric.unit == "percentage" {
        "Last 7 days in UTC, change in percentage points"
    } else {
        "Last 7 days in UTC, net change"
    };
    let page_is_empty = page.logs.is_empty();
    let logs = page
        .logs
        .into_iter()
        .map(|event| {
            let metric = totals.iter().find(|total| total.key == event.metric);
            let unit = metric.map_or("count", |metric| metric.unit.as_str());
            let mut row = LogEntry::new(
                event.id.to_string(),
                metric.map_or(event.metric, |metric| metric.label.clone()),
            );
            row.detail = Some(amount(Some(event.amount), unit));
            row.category = Some(event.language);
            row.source = Some(event.source);
            row.time = Some(event.occurred_at.format("%d %b %Y, %H:%M UTC").to_string());
            row.datetime = Some(event.occurred_at.to_rfc3339());
            row
        })
        .collect::<Vec<_>>();
    let log_options = LogOptions {
        empty_title: "No recent activity".into(),
        empty_description: Some("Connect a learning source to start recording activity.".into()),
        ..Default::default()
    };
    let progress_card = japanese.map(|progress| {
        let value = progress.percentage.to_f64().unwrap_or_default();
        view! {
            <section class="ak-section progress-card" id="dashboard-progress">
                <div class="section-heading"><div><h2>"Japanese progress"</h2><p id="dashboard-preset">{format!("{} preset", user.progress_preset)}</p></div>{icon("chart-line")}</div>
                <p class="progress-number"><Counter value=value options=CounterOptions {
                    decimals: 2, suffix: "%".into(), ..Default::default()
                } /></p>
                <ProgressBar value=value label="Japanese progress" />
                <div id="dashboard-stage">
                    <h3>{progress.stage.title().to_owned()}</h3>
                    <p class="muted">{format!("Stage {} of 34", progress.stage.stage)}</p>
                    <p class="stage-description">{progress.stage.description().to_owned()}</p>
                </div>
                <a href="/settings/profile">"Progress preferences"{icon("arrow-right")}</a>
            </section>
        }
    });
    let body = view! {
        {heading("Learning dashboard", "")}
        <div id="dashboard-stats">
            <Carousel label="Quick stats" options=stats_options children=Box::new(move || cards) />
        </div>
        <div class="insights" id="dashboard-insights">
            <Section class="chart-card">
                <div class="section-heading">
                    <div><h2>"Daily activity"</h2><p id="daily-activity-label">{activity_label}</p></div>
                    <form class="chart-filter" method="get" action="/" data-auto-submit="" data-live-filter="daily-activity-label daily-activity">
                        <label><span class="visually-hidden">"Daily activity metric"</span><select class="ak-input" name="metric">{metric_options}</select></label>
                        <noscript><Button kind=ButtonType::Submit variant=ButtonVariant::Outline>"Update chart"</Button></noscript>
                    </form>
                </div>
                <div id="daily-activity">{charts::activity(series)}</div>
            </Section>
            {progress_card}
        </div>
        <section class="ak-section" id="dashboard-recent">
            <div class="section-heading"><h2>"Recent activity"</h2><a href="/data">"View learning data"{icon("arrow-right")}</a></div>
            <LogView entries=logs label="Recent activity" options=log_options />
            <div id="dashboard-connect">
                {page_is_empty.then(|| view! { <a href="/docs/api">"Read the API guide"</a> })}
            </div>
        </section>
    };
    if query.live == Some(true) {
        return Ok(super::styles::fragment(body.to_html()).into_response());
    }
    Ok(shell(&user, "dashboard", "Dashboard", body).into_response())
}

fn stat_card(total: &Total, symbol: &'static str) -> impl IntoView {
    let options = CounterOptions {
        decimals: if total.unit == "count" { 0 } else { 2 },
        grouping: Some(','),
        suffix: match total.unit.as_str() {
            "hours" => " h",
            "percentage" => "%",
            _ => "",
        }
        .into(),
        ..Default::default()
    };
    let value = total
        .value
        .and_then(|value| value.to_f64())
        .unwrap_or(f64::NAN);
    view! {
        <section class="ak-section stat-card" data-stat=total.key.clone()>
            <div>{icon(symbol)}<h2>{total.label.clone()}</h2></div>
            <p><Counter value=value options=options /></p>
        </section>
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
        let target = self
            .target
            .map(|value| format!("&target={value}"))
            .unwrap_or_default();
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
            format!(
                "/data?offset={offset}&days={}{target}",
                self.days.unwrap_or(90)
            ),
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
    let maturity = crate::kanji::maturity(&app.db, user.id);
    let (totals, logs, metrics, maturity) = tokio::try_join!(totals, logs, metrics, maturity)?;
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
        .map(|range| PickerItem::new(range.to_string(), format!("{range} days")))
        .collect::<Vec<_>>();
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
    let target = query.target.map(|value| value.to_string());
    let body = view! {
        {heading("Learning data", "Browse your metrics and the events that contribute to them.")}
        <Section class="chart-card">
            <div class="section-heading">
                <div><h2>"Progress over time"</h2><p id="history-label">{history_label}</p></div>
                <form id="learning-filters" class="chart-filter" method="get" action="/data" data-auto-submit=""
                    data-live-filter="history-label learning-history forecasts event-results">
                    {target.map(|value| view! { <input type="hidden" name="target" value=value /> })}
                    <label><span class="visually-hidden">"Progress metric"</span><select class="ak-input" name="chart_metric">{history_metrics}</select></label>
                    <SegmentedPicker name="days" label="Progress range" selected=days.to_string() items=ranges class="history-range" size=aikyatchi::ButtonSize::Small />
                    <noscript><Button kind=ButtonType::Submit variant=ButtonVariant::Outline>"Update chart"</Button></noscript>
                </form>
            </div>
            <div id="learning-history">{charts::history(series)}</div>
        </Section>
        {forecasts}
        <Section>
            <div class="section-heading"><h2>"Event log"</h2></div>
            <div class="filter-grid">
                <Field label="Metric"><select class="ak-input" form="learning-filters" name="metric"><option value="">"All metrics"</option>{event_metrics}</select></Field>
                <Field label="Source"><input class="ak-input" form="learning-filters" name="source" placeholder="anki" value=query.source.unwrap_or_default() maxlength="64" /></Field>
                <Field label="Language"><input class="ak-input" form="learning-filters" name="language" placeholder="ja" value=query.language.unwrap_or_default() maxlength="35" /></Field>
                <Field label="From (UTC)"><input class="ak-input" form="learning-filters" type="date" name="from" value=query.from.unwrap_or_default() /></Field>
                <Field label="Before (UTC)"><input class="ak-input" form="learning-filters" type="date" name="to" value=query.to.unwrap_or_default() /></Field>
                <button class="ak-button" data-variant="outline" type="submit" data-filter-submit="" form="learning-filters">"Filter"</button>
            </div>
            <AnimatedResults id="event-results">
                <div class="section-heading"><h3>"Metric totals"</h3></div>
                {totals_table(totals)}
                <div class="section-heading"><h3>"Entries"</h3></div>
                {listing}
                {(previous.is_some() || next.is_some()).then(|| view! {
                    <nav class="pagination" aria-label="Event log pages">
                        {previous.map(|url| view! { <a class="ak-button" data-variant="outline" href=url>{icon("chevron-left")}"Previous"</a> })}
                        {next.map(|url| view! { <a class="ak-button" data-variant="outline" href=url>"Next"{icon("chevron-right")}</a> })}
                    </nav>
                })}
            </AnimatedResults>
        </Section>
        {encrypted}
        {super::kanji::grid(maturity, user.private_logs_enabled)}
        <script type="module" src="/assets/learning-tools.js"></script>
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
            <td><Badge tone=if user.is_admin { Tone::Info } else { Tone::Neutral }>{if user.is_admin { "Administrator" } else { "Learner" }}</Badge></td>
            <td><Badge tone=if user.must_change_password { Tone::Warning } else { Tone::Success }>{if user.must_change_password { "Setup pending" } else { "Active" }}</Badge></td>
        </tr>
    }).collect_view();
    let body = view! {
        {heading("Administration", "Manage user accounts and view their learning totals.")}
        <Section>
            <div class="section-heading"><h2>"Users"</h2></div>
            <Table label="Users" head=|| view! {
                <tr><th scope="col">"Name"</th><th scope="col">"Username"</th><th scope="col">"Role"</th><th scope="col">"Status"</th></tr>
            }>
                {rows}
            </Table>
            {(offset > 0 || more).then(|| view! {
                <nav class="pagination" aria-label="User pages">
                    {(offset > 0).then(|| view! { <a class="ak-button" data-variant="outline" href=format!("/admin?max={max}&offset={}", (offset - max).max(0))>"Previous"</a> })}
                    {more.then(|| view! { <a class="ak-button" data-variant="outline" href=format!("/admin?max={max}&offset={}", offset + max)>"Next"</a> })}
                </nav>
            })}
        </Section>
        <Section>
            <div class="section-heading"><div><h2>"Add user"</h2><p>"The user will choose a new password the first time they sign in."</p></div></div>
            <form class="padded filter-grid" action="/admin" method="post" autocomplete="off">
                <Field label="Username"><input class="ak-input" name="username" pattern=r"[a-z0-9_\-]{3,40}" required /></Field>
                <Field label="Display name"><input class="ak-input" name="display_name" maxlength="80" required /></Field>
                <Field label="Temporary password"><input class="ak-input" name="password" type="password" autocomplete="new-password" minlength="12" maxlength="1024" required /></Field>
                <Button kind=ButtonType::Submit variant=ButtonVariant::Primary>{icon("plus")}"Add user"</Button>
            </form>
        </Section>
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
        <Section><div class="section-heading"><h2>"Learning totals across all languages"</h2></div>{totals_table(totals)}</Section>
        <Section><div class="section-heading"><h2>"Recent activity"</h2></div>{list}</Section>
        {(!profile.is_admin).then(|| view! {
            <Section>
                <details class="danger"><summary>"Delete account"</summary>
                    <p>"This permanently deletes the account, its metrics, and its events."</p>
                    <form method="post" action=format!("/admin/{id}/delete")>
                        <Field label="Type the username to confirm"><input class="ak-input" name="username" required /></Field>
                        <Button kind=ButtonType::Submit variant=ButtonVariant::Danger>"Permanently delete account"</Button>
                    </form>
                </details>
            </Section>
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
