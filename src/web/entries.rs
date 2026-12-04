use aikyatchi::{
    Badge, Button, ButtonType, ButtonVariant, EmptyState, Field, Notice, SearchInput,
    SearchOptions, Table, Tone,
};
use chrono::NaiveDate;
use leptos::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    error::{Error, Result},
    learning::{self, Filter, Metric, Page, Pagination},
};

use super::components::{AnimatedResults, amount, icon};

const PAGE_SIZE: i64 = 10;

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct EntryFilters {
    q: Option<String>,
    metric: Option<String>,
    source: Option<String>,
    language: Option<String>,
    from: Option<String>,
    to: Option<String>,
    offset: Option<i64>,
}

impl EntryFilters {
    pub fn filter(&self) -> Result<Filter> {
        fn date(value: Option<&str>) -> Result<Option<NaiveDate>> {
            value
                .filter(|value| !value.is_empty())
                .map(|value| {
                    value
                        .parse()
                        .map_err(|_| Error::bad("Use dates in YYYY-MM-DD format"))
                })
                .transpose()
        }
        Ok(Filter {
            metric: self.metric.clone().filter(|value| !value.is_empty()),
            source: self.source.clone().filter(|value| !value.is_empty()),
            language: self.language.clone().filter(|value| !value.is_empty()),
            from: date(self.from.as_deref())?,
            to: date(self.to.as_deref())?,
        })
    }

    pub fn pagination(&self) -> Pagination {
        Pagination {
            max: Some(PAGE_SIZE),
            offset: self.offset,
        }
    }

    pub fn search(&self) -> Option<&str> {
        self.q.as_deref()
    }

    pub fn link(&self, path: &str, offset: Option<i64>, deleted: bool) -> String {
        let mut filters = self.clone();
        filters.offset = offset;
        let query = serde_urlencoded::to_string(filters).expect("entry filters are form encodable");
        let confirmation = if deleted { "entry_deleted=true&" } else { "" };
        format!("{path}?{confirmation}{query}")
    }
}

pub fn browser(
    metrics: &[Metric],
    filters: EntryFilters,
    page: Page,
    deleted: bool,
) -> impl IntoView + use<> {
    let metric_options = metrics.iter().map(|metric| view! {
        <option value=metric.key.clone() selected=filters.metric.as_deref() == Some(metric.key.as_str())>
            {metric.label.clone()}
        </option>
    }).collect_view();
    let no_entries = page.logs.is_empty();
    let previous = (page.offset > 0).then(|| {
        format!(
            "{}#entries",
            filters.link("/entries", Some((page.offset - page.max).max(0)), false)
        )
    });
    let next = page
        .next_offset
        .map(|offset| format!("{}#entries", filters.link("/entries", Some(offset), false)));
    let rows = page.logs.into_iter().map(|entry| {
        let (label, unit) = metrics.iter().find(|metric| metric.key == entry.metric)
            .map_or((entry.metric.as_str(), "count"), |metric| (metric.label.as_str(), metric.unit.as_str()));
        let label = label.to_owned();
        let kind = if unit == "percentage" {
            "Snapshot"
        } else if learning::is_checkpoint(&entry.source, &entry.metadata) {
            "Checkpoint"
        } else if entry.metadata["baseline"].as_bool() == Some(true) {
            "Opening import"
        } else {
            "Addition"
        };
        let action = filters.link(&format!("/entries/{}/delete", entry.id), filters.offset, false);
        let note = entry.metadata["note"].as_str().map(str::to_owned);
        view! {
            <tr>
                <th scope="row">{label}
                    <div class="ak-cluster entry-description">
                        <Badge>{kind}</Badge><small>{entry.source}" / "{entry.language}</small>
                    </div>
                    {note.map(|note| view! { <small class="entry-note">{note}</small> })}
                </th>
                <td>{amount(Some(entry.amount), unit)}</td>
                <td><time datetime=entry.occurred_at.to_rfc3339()>
                    {entry.occurred_at.format("%d %b %Y, %H:%M").to_string()}
                </time></td>
                <td>
                    <form method="post" action=action>
                        <button type="submit" class="ak-button entry-delete-button" data-variant="outline" data-confirm-delete="" hidden
                            aria-label="Delete entry" title="Delete entry">
                            <span class="delete-idle-icon">{icon("trash")}</span>
                            <span class="delete-confirm-icon">{icon("check")}</span>
                        </button>
                        <noscript>
                            <details class="danger entry-delete">
                                <summary>"Delete"</summary>
                                <Button kind=ButtonType::Submit variant=ButtonVariant::Danger>"Permanently delete"</Button>
                            </details>
                        </noscript>
                    </form>
                </td>
            </tr>
        }.into_any()
    }).collect_view();
    view! {
        <section id="entries" class="ak-section entry-browser" aria-labelledby="entries-heading">
            <h3 id="entries-heading">"Browse entries"</h3>
            {deleted.then(|| view! { <Notice tone=Tone::Success announce=true>"Learning entry deleted."</Notice> })}
            <SearchInput id="entry-search" label="Search entries" action="/entries#entries"
                value=filters.q.unwrap_or_default() class="filter-search"
                options=SearchOptions {
                    placeholder: "Amount, note, or entry ID".into(),
                    max_recents: 0,
                    max_width: "100%".into(),
                    ..Default::default()
                }
                attr:data-auto-submit=""
                attr:data-live-filter="entry-results"
                fields=ToChildren::to_children(move || view! {
                    <div class="filter-grid">
                        <Field label="Metric"><select class="ak-input" name="metric"><option value="">"All metrics"</option>{metric_options}</select></Field>
                        <Field label="Source"><input class="ak-input" name="source" maxlength="64" value=filters.source.unwrap_or_default() placeholder="manual" /></Field>
                        <Field label="Language"><input class="ak-input" name="language" maxlength="35" value=filters.language.unwrap_or_default() placeholder="ja" /></Field>
                        <Field label="From (UTC)"><input class="ak-input" name="from" type="date" value=filters.from.unwrap_or_default() /></Field>
                        <Field label="Before (UTC)"><input class="ak-input" name="to" type="date" value=filters.to.unwrap_or_default() /></Field>
                        <button class="ak-button" data-variant="outline" type="submit" formnovalidate data-filter-submit="">"Filter"</button>
                        <a href="/entries#entries">"Clear filters"</a>
                    </div>
                })
            />
            <AnimatedResults id="entry-results">
            {if no_entries {
                view! { <EmptyState title="No entries match these filters." /> }.into_any()
            } else {
                view! {
                    <Table label="Learning entries" head=|| view! {
                        <tr><th scope="col">"Entry"</th><th scope="col">"Amount"</th><th scope="col">"Time (UTC)"</th><th scope="col">"Actions"</th></tr>
                    }>
                        {rows}
                    </Table>
                }.into_any()
            }}
            {(previous.is_some() || next.is_some()).then(|| view! {
                <nav class="pagination" aria-label="Entry pages">
                    {previous.map(|url| view! { <a class="ak-button" data-variant="outline" href=url>"Previous"</a> })}
                    {next.map(|url| view! { <a class="ak-button" data-variant="outline" href=url>"Next"</a> })}
                </nav>
            })}
            </AnimatedResults>
        </section>
    }
}
