use aikyatchi::{
    Badge, ButtonSize, ButtonVariant, Counter, CounterOptions, EmptyState, Field, Link, Section,
    Table, Tone,
};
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
    components::{heading, icon, link_button, shell, stat_section},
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
    let filter = scope.filter;
    let cards = view! {
        {stat_section("Recorded activity".into(), Some("clock"), duration(summary.totals.active_ms), None)}
        {stat_section("Pauses".into(), Some("activity"), view! {
            <Counter value=summary.totals.pause_count as f64 options=CounterOptions { grouping: Some(','), ..Default::default() } />
        }, Some("pauses".into()))}
        {stat_section("Paused time".into(), Some("clock"), duration(summary.totals.paused_ms), None)}
        {stat_section("Terms mined".into(), Some("book-open"), view! {
            <Counter value=summary.totals.terms_mined as f64 options=CounterOptions { grouping: Some(','), ..Default::default() } />
        }, Some("terms_mined".into()))}
    };
    let clients = summary
        .clients
        .into_iter()
        .map(|stats| {
            let link = url(
                &Filter {
                    client: Some(stats.client.clone()),
                    ..filter.clone()
                },
                None,
            );
            view! {
                <tr>
                    <th scope="row"><Link href=link>{stats.client}</Link></th>
                    {count_cells(stats.counts)}
                </tr>
            }
        })
        .collect_view();
    let mut resource_label = summary
        .resources
        .first()
        .map(|resource| resource.title.clone());
    let resources_empty = summary.resources.is_empty();
    let resources = summary
        .resources
        .into_iter()
        .map(|resource| {
            let alternative_title = resource
                .resource_id
                .is_none()
                .then(|| resource.title.clone());
            let link = url(
                &Filter {
                    client: Some(resource.client.clone()),
                    resource_id: resource.resource_id,
                    resource_title: alternative_title,
                    resource_kind: resource.resource_kind.clone(),
                    ..filter.clone()
                },
                None,
            );
            view! {
                <tr>
                    <th scope="row">
                        <Link href=link>{resource.title}</Link>
                        {resource.resource_kind.map(|kind| view! { <small class="entry-description">{kind.replace('_', " ")}</small> })}
                    </th>
                    <td><code>{resource.client}</code></td>
                    {count_cells(resource.counts)}
                </tr>
            }
        })
        .collect_view();
    let activity_empty = page.events.is_empty();
    let events = page.events.into_iter().map(event_row).collect_view();
    let previous = (page.offset > 0).then(|| url(&filter, Some((page.offset - page.max).max(0))));
    let next = page.next_offset.map(|offset| url(&filter, Some(offset)));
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
    let Filter {
        client,
        kind,
        language,
        from,
        to,
        resource_id,
        resource_title,
        resource_kind,
        anime_key,
        session_id,
        genre,
    } = filter;
    let open_advanced = anime_key.is_some() || session_id.is_some() || genre.is_some();
    let body = view! {
        {heading("Telemetry", "Explore activity recorded by your learning clients.")}
        {super::components::report_tabs("/telemetry")}
        <Section title="Filter telemetry">
            <form class="filter-grid" method="get" action="/telemetry" data-auto-submit="" data-live-filter="telemetry-results resource-filter">
                <Field label="Client">
                    <input class="ak-input" name="client" maxlength="64" value=client.unwrap_or_default() />
                </Field>
                <Field label="Event kind">
                    <input class="ak-input" name="kind" maxlength="64" value=kind.unwrap_or_default() />
                </Field>
                <Field label="Language">
                    <input class="ak-input" name="language" maxlength="35" value=language.unwrap_or_default() />
                </Field>
                <Field label="From (UTC)">
                    <input class="ak-input" type="date" name="from" value=from.unwrap_or_default() />
                </Field>
                <Field label="Before (UTC)">
                    <input class="ak-input" type="date" name="to" value=to.unwrap_or_default() />
                </Field>
                {resource_id.map(|value| view! { <input type="hidden" name="resource_id" value=value /> })}
                {resource_title.map(|value| view! { <input type="hidden" name="resource_title" value=value /> })}
                {resource_kind.map(|value| view! { <input type="hidden" name="resource_kind" value=value /> })}
                <details class="advanced-filters" open=open_advanced>
                    <summary>"Advanced filters"</summary>
                    <div class="filter-grid">
                        <Field label="Anime key">
                            <input class="ak-input" name="anime_key" value=anime_key.unwrap_or_default() />
                        </Field>
                        <Field label="Session ID">
                            <input class="ak-input" name="session_id" value=session_id.unwrap_or_default() />
                        </Field>
                        <Field label="Genre">
                            <input class="ak-input" name="genre" value=genre.unwrap_or_default() />
                        </Field>
                    </div>
                </details>
                <button class="ak-button" data-variant="secondary" type="submit" data-filter-submit="">"Filter"</button>
                {link_button("/telemetry", ButtonVariant::Secondary, ButtonSize::Medium, "Reset filters")}
            </form>
            <div id="resource-filter">{clear_resource.map(|link| view! {
                <div class="telemetry-resource-filter">
                    <Badge tone=Tone::Info>{resource_label}</Badge>
                    <Link href=link>"Clear resource filter"</Link>
                </div>
            })}</div>
        </Section>
        <div class="results-grid" id="telemetry-results">
            <section class="ak-grid quick-stats" aria-label="Telemetry totals">{cards}</section>
            <Section title="Clients">
                {if summary.totals.event_count == 0 {
                    view! {
                        <EmptyState title="No telemetry matches these filters.">
                            <Link href="/docs/telemetry">"Connect a source"</Link>
                        </EmptyState>
                    }.into_any()
                } else {
                    view! {
                        <Table label="Telemetry clients"
                            head=|| view! {
                                <tr><th scope="col">"Client"</th>{count_headers()}</tr>
                            }>
                            {clients}
                        </Table>
                    }.into_any()
                }}
            </Section>
            <Section title="Resources">
                {if resources_empty {
                    view! { <EmptyState title="No matching events include a resource." /> }.into_any()
                } else {
                    view! {
                        <Table label="Telemetry resources"
                            head=|| view! {
                                <tr><th scope="col">"Resource"</th><th scope="col">"Client"</th>{count_headers()}</tr>
                            }>
                            {resources}
                        </Table>
                    }.into_any()
                }}
            </Section>
            <Section title="Event log">
                <div class="ak-stack">
                    {if activity_empty {
                        view! { <EmptyState title="No events on this page." /> }.into_any()
                    } else {
                        view! {
                            <Table label="Telemetry events"
                                head=|| view! {
                                    <tr>
                                        <th scope="col">"Time (UTC)"</th>
                                        <th scope="col">"Event"</th>
                                        <th scope="col">"Client"</th>
                                        <th scope="col">"Resource"</th>
                                        <th scope="col" data-align="end">"Duration"</th>
                                    </tr>
                                }>
                                {events}
                            </Table>
                        }.into_any()
                    }}
                    {(previous.is_some() || next.is_some()).then(|| view! {
                        <nav class="ak-cluster pagination" aria-label="Telemetry pages">
                            {previous.map(|link| link_button(link, ButtonVariant::Secondary, ButtonSize::Small, "Previous"))}
                            {next.map(|link| link_button(link, ButtonVariant::Secondary, ButtonSize::Small, "Next"))}
                        </nav>
                    })}
                </div>
            </Section>
        </div>
    };
    Ok(shell(&user, "telemetry", "Telemetry", body).into_response())
}

fn count_headers() -> impl IntoView {
    view! {
        <th scope="col" data-align="end">"Active time"</th>
        <th scope="col" data-align="end">"Pauses"</th>
        <th scope="col" data-align="end">"Paused time"</th>
        <th scope="col" data-align="end">"Terms mined"</th>
        <th scope="col" data-align="end">"Events"</th>
    }
}

fn count_cells(counts: Counts) -> impl IntoView {
    view! {
        <td data-align="end">{duration(counts.active_ms)}</td>
        <td data-align="end">{counts.pause_count}</td>
        <td data-align="end">{duration(counts.paused_ms)}</td>
        <td data-align="end">{counts.terms_mined}</td>
        <td data-align="end">{counts.event_count}</td>
    }
}

fn event_row(event: Event) -> impl IntoView {
    let data = event.data;
    view! {
        <tr>
            <td data-nowrap=""><time datetime=data.occurred_at.to_rfc3339()>{data.occurred_at.format("%d %b %Y, %H:%M:%S").to_string()}</time></td>
            <th scope="row">
                <Link href=format!("/telemetry/{}", event.id)>{kind_label(&data.kind)}</Link>
                {data.term.map(|term| view! { <small class="entry-note">{term}</small> })}
            </th>
            <td><code>{data.client}</code></td>
            <td>{data.resource.map(|resource| resource.0.title).unwrap_or_default()}</td>
            <td data-align="end">{data.duration_ms.map(duration).unwrap_or_default()}</td>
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
        <Link class="back-link" href="/telemetry">{icon("chevron-left")}<span>"Telemetry"</span></Link>
        {heading(&title, &format!("Recorded by {}", data.client))}
        <Section class="telemetry-detail" title="Event details">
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
        </Section>
        {metadata.map(|json| view! {
            <Section class="prose" title="Metadata"><pre><code>{json}</code></pre></Section>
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
