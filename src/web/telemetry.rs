use axum::{
    extract::{Path, Query, State},
    response::{IntoResponse, Response},
};
use leptos::prelude::*;
use uuid::Uuid;

use crate::{
    App,
    auth::Web,
    error::Error,
    learning::Pagination,
    telemetry::{self, Counts, Event, Filter},
};

use super::{
    UiResult,
    components::{heading, icon, shell},
    guard,
};

pub async fn dashboard(
    State(app): State<App>,
    Web(identity): Web,
    Query(filter): Query<Filter>,
    Query(pagination): Query<Pagination>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let scope = filter.scope(true)?;
    let (summary, page) = tokio::try_join!(
        telemetry::summary(&app.db, user.id, &scope),
        telemetry::list(
            &app.db,
            user.id,
            &scope,
            Pagination {
                max: Some(25),
                offset: pagination.offset
            }
        ),
    )?;
    let filter = &scope.filter;
    let cards = [
        ("Recorded activity", duration(summary.totals.active_ms)),
        ("Pauses", summary.totals.pause_count.to_string()),
        ("Paused time", duration(summary.totals.paused_ms)),
        ("Terms mined", summary.totals.terms_mined.to_string()),
    ]
    .into_iter()
    .map(|(name, value)| {
        view! {
            <article class="panel stat-card"><h2>{name}</h2><p>{value}</p></article>
        }
    })
    .collect_view();
    let clients = summary.clients.into_iter().map(|stats| {
        let link = url(&Filter { client: Some(stats.client.clone()), ..filter.clone() }, None);
        view! { <tr><th scope="row"><a href=link>{stats.client}</a></th>{count_cells(stats.counts)}</tr> }
    }).collect_view();
    let mut resource_label = summary
        .resources
        .first()
        .map(|resource| resource.title.clone());
    let resources_empty = summary.resources.is_empty();
    let resources = summary.resources.into_iter().map(|resource| {
        let alternative_title = resource.resource_id.is_none().then(|| resource.title.clone());
        let link = url(&Filter {
            client: Some(resource.client.clone()), resource_id: resource.resource_id,
            resource_title: alternative_title, resource_kind: resource.resource_kind.clone(),
            ..filter.clone()
        }, None);
        view! {
            <tr>
                <th scope="row"><a href=link>{resource.title}</a>
                    {resource.resource_kind.map(|kind| view! { <small class="entry-description">{kind.replace('_', " ")}</small> })}
                </th>
                <td>{resource.client}</td>
                {count_cells(resource.counts)}
            </tr>
        }
    }).collect_view();
    let activity_empty = page.events.is_empty();
    let events = page.events.into_iter().map(event_row).collect_view();
    let previous = (page.offset > 0).then(|| url(filter, Some((page.offset - page.max).max(0))));
    let next = page.next_offset.map(|offset| url(filter, Some(offset)));
    let selected_resource = filter
        .resource_id
        .as_ref()
        .or(filter.resource_title.as_ref())
        .or(filter.resource_kind.as_ref());
    if resource_label.is_none() {
        resource_label = selected_resource.cloned();
    }
    let clear_resource = selected_resource.map(|_| {
        url(
            &Filter {
                resource_id: None,
                resource_kind: None,
                resource_title: None,
                ..filter.clone()
            },
            None,
        )
    });
    let body = view! {
        {heading("Telemetry", "Explore activity recorded by your learning clients.")}
        {super::components::report_tabs("/telemetry")}
        <section class="panel">
            <div class="section-heading"><h2>"Filter telemetry"</h2></div>
            <form class="filter-grid filter-toolbar" method="get" action="/telemetry" data-auto-submit="" data-live-filter="telemetry-results resource-filter">
                <label>"Client"<input name="client" maxlength="64" value=filter.client.clone().unwrap_or_default() /></label>
                <label>"Event kind"<input name="kind" maxlength="64" value=filter.kind.clone().unwrap_or_default() /></label>
                <label>"Language"<input name="language" maxlength="35" value=filter.language.clone().unwrap_or_default() /></label>
                <label>"From (UTC)"<input type="date" name="from" value=filter.from.clone().unwrap_or_default() /></label>
                <label>"Before (UTC)"<input type="date" name="to" value=filter.to.clone().unwrap_or_default() /></label>
                {filter.resource_id.clone().map(|value| view! { <input type="hidden" name="resource_id" value=value /> })}
                {filter.resource_title.clone().map(|value| view! { <input type="hidden" name="resource_title" value=value /> })}
                {filter.resource_kind.clone().map(|value| view! { <input type="hidden" name="resource_kind" value=value /> })}
                <details class="advanced-filters" open=filter.anime_key.is_some() || filter.session_id.is_some() || filter.genre.is_some()>
                    <summary>"Advanced filters"</summary>
                    <div class="filter-grid">
                <label>"Anime key"<input name="anime_key" value=filter.anime_key.clone().unwrap_or_default() /></label>
                <label>"Session ID"<input name="session_id" value=filter.session_id.clone().unwrap_or_default() /></label>
                <label>"Genre"<input name="genre" value=filter.genre.clone().unwrap_or_default() /></label>
                    </div>
                </details>
                <button class="button" type="submit" data-filter-submit="">"Filter"</button>
                <a class="button" href="/telemetry">"Reset filters"</a>
            </form>
            <div id="resource-filter">{clear_resource.map(|link| view! {
                <div class="telemetry-resource-filter">
                    <strong>{resource_label}</strong><a href=link>"Clear resource filter"</a>
                </div>
            })}</div>
        </section>
        <div class="results-grid" id="telemetry-results">
        <section class="quick-stats" aria-label="Telemetry totals">{cards}</section>
        <section class="panel">
            <div class="section-heading"><h2>"Clients"</h2></div>
            {if summary.totals.event_count == 0 {
                view! { <p class="empty">"No telemetry matches these filters."<a href="/docs/telemetry">"Connect a source"</a></p> }.into_any()
            } else {
                view! { <div class="table-wrap"><table>
                    <thead><tr><th>"Client"</th>{count_headers()}</tr></thead><tbody>{clients}</tbody>
                </table></div> }.into_any()
            }}
        </section>
        <section class="panel">
            <div class="section-heading"><h2>"Resources"</h2></div>
            {if resources_empty {
                view! { <p class="empty">"No matching events include a resource."</p> }.into_any()
            } else {
                view! { <div class="table-wrap"><table>
                    <thead><tr><th>"Resource"</th><th>"Client"</th>{count_headers()}</tr></thead><tbody>{resources}</tbody>
                </table></div> }.into_any()
            }}
        </section>
        <section class="panel">
            <div class="section-heading"><h2>"Event log"</h2></div>
            {if activity_empty {
                view! { <p class="empty">"No events on this page."</p> }.into_any()
            } else {
                view! { <div class="table-wrap"><table>
                    <thead><tr><th>"Time (UTC)"</th><th>"Event"</th><th>"Client"</th><th>"Resource"</th><th>"Duration"</th></tr></thead>
                    <tbody>{events}</tbody>
                </table></div> }.into_any()
            }}
            {(previous.is_some() || next.is_some()).then(|| view! {
                <nav class="pagination" aria-label="Telemetry pages">
                    {previous.map(|link| view! { <a class="button" href=link>"Previous"</a> })}
                    {next.map(|link| view! { <a class="button" href=link>"Next"</a> })}
                </nav>
            })}
        </section>
        </div>
    };
    Ok(shell(&user, "telemetry", "Telemetry", body).into_response())
}

fn count_headers() -> impl IntoView {
    view! { <th>"Active time"</th><th>"Pauses"</th><th>"Paused time"</th><th>"Terms mined"</th><th>"Events"</th> }
}

fn count_cells(counts: Counts) -> impl IntoView {
    view! {
        <td>{duration(counts.active_ms)}</td><td>{counts.pause_count}</td><td>{duration(counts.paused_ms)}</td>
        <td>{counts.terms_mined}</td><td>{counts.event_count}</td>
    }
}

fn event_row(event: Event) -> impl IntoView {
    let data = event.data;
    view! {
        <tr>
            <td><time datetime=data.occurred_at.to_rfc3339()>{data.occurred_at.format("%d %b %Y, %H:%M:%S").to_string()}</time></td>
            <th scope="row"><a href=format!("/telemetry/{}", event.id)>{kind_label(&data.kind)}</a>
                {data.term.map(|term| view! { <small class="entry-note">{term}</small> })}
            </th>
            <td>{data.client}</td>
            <td>{data.resource.map(|resource| resource.0.title).unwrap_or_default()}</td>
            <td>{data.duration_ms.map(duration).unwrap_or_default()}</td>
        </tr>
    }
}

pub async fn detail(
    State(app): State<App>,
    Web(identity): Web,
    Path(id): Path<Uuid>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let event = telemetry::get(&app.db, user.id, id).await?;
    let data = event.data;
    let title = kind_label(&data.kind);
    let metadata = if data
        .metadata
        .as_object()
        .is_some_and(|fields| !fields.is_empty())
    {
        Some(serde_json::to_string_pretty(&data.metadata).map_err(Error::internal)?)
    } else {
        None
    };
    let body = view! {
        <a class="back-link" href="/telemetry">{icon("chevron-left")}"Telemetry"</a>
        {heading(&title, &format!("Recorded by {}", data.client))}
        <section class="panel padded telemetry-detail">
            <h2>"Event details"</h2>
            <dl>
                <dt>"Event ID"</dt><dd><code>{id.to_string()}</code></dd>
                <dt>"Client"</dt><dd><code>{data.client}</code></dd>
                <dt>"Event kind"</dt><dd><code>{data.kind}</code></dd>
                <dt>"Time (UTC)"</dt><dd><time datetime=data.occurred_at.to_rfc3339()>{data.occurred_at.format("%d %b %Y, %H:%M:%S%.3f").to_string()}</time></dd>
                <dt>"Language"</dt><dd>{data.language}</dd>
                {data.duration_ms.map(|ms| view! { <dt>"Duration"</dt><dd>{exact_duration(ms)}</dd> })}
                {data.term.map(|term| view! { <dt>"Term"</dt><dd>{term}</dd> })}
                {data.resource.map(|resource| view! {
                    <dt>"Resource"</dt><dd>{resource.0.title}</dd>
                    {resource.0.kind.map(|kind| view! { <dt>"Resource kind"</dt><dd>{kind}</dd> })}
                    {resource.0.id.map(|id| view! { <dt>"Resource ID"</dt><dd><code>{id}</code></dd> })}
                    {resource.0.position_ms.map(|ms| view! { <dt>"Position in resource"</dt><dd>{exact_duration(ms)}</dd> })}
                })}
                {data.external_id.map(|id| view! { <dt>"External ID"</dt><dd><code>{id}</code></dd> })}
            </dl>
        </section>
        {metadata.map(|json| view! {
            <section class="panel padded prose"><h2>"Metadata"</h2><pre><code>{json}</code></pre></section>
        })}
    };
    Ok(shell(&user, "telemetry", "Telemetry", body).into_response())
}

fn url(filter: &Filter, offset: Option<i64>) -> String {
    let mut query =
        serde_urlencoded::to_string(filter).expect("telemetry filters are form encodable");
    if let Some(offset) = offset {
        query.push_str(&format!("&offset={offset}"));
    }
    format!("/telemetry?{query}")
}

fn kind_label(kind: &str) -> String {
    match kind {
        "activity" => "Activity".into(),
        "pause" => "Pause".into(),
        "term_mined" => "Term mined".into(),
        _ => kind.replace('_', " "),
    }
}

fn duration(ms: i64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!("{} h {} min", seconds / 3600, (seconds / 60) % 60)
    } else if seconds >= 60 {
        format!("{} min {} s", seconds / 60, seconds % 60)
    } else if ms % 1000 != 0 {
        format!("{:.3} s", ms as f64 / 1000.0)
    } else {
        format!("{seconds} s")
    }
}

fn exact_duration(ms: i64) -> String {
    format!("{} ({ms} ms)", duration(ms))
}
