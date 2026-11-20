use chrono::NaiveDate;
use leptos::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    error::{Error, Result},
    learning::{self, Filter, Metric, Page, Pagination},
};

use super::components::{amount, icon};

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
                    <small class="entry-description">{kind}" / "{entry.source}" / "{entry.language}</small>
                    {note.map(|note| view! { <small class="entry-note">{note}</small> })}
                </th>
                <td>{amount(Some(entry.amount), unit)}</td>
                <td><time datetime=entry.occurred_at.to_rfc3339()>
                    {entry.occurred_at.format("%d %b %Y, %H:%M").to_string()}
                </time></td>
                <td>
                    <form method="post" action=action>
                        <button type="submit" class="button entry-delete-button" data-confirm-delete="" hidden
                            aria-label="Delete entry" title="Delete entry">
                            <span class="delete-idle-icon">{icon("trash")}</span>
                            <span class="delete-confirm-icon">{icon("check")}</span>
                        </button>
                        <noscript>
                            <details class="danger entry-delete">
                                <summary>"Delete"</summary>
                                <button type="submit" class="button danger-button">"Permanently delete"</button>
                            </details>
                        </noscript>
                    </form>
                </td>
            </tr>
        }
    }).collect_view();
    view! {
        <section id="entries" class="entry-browser panel padded" aria-labelledby="entries-heading">
            <h3 id="entries-heading">"Browse entries"</h3>
            {deleted.then(|| view! { <p class="notice" role="status">"Learning entry deleted."</p> })}
            <form action="/entries#entries" method="get" class="filter-grid" data-auto-submit="" data-live-filter="entry-results">
                <label>"Search entries"<input name="q" type="search" data-live-search="" maxlength="120" value=filters.q.unwrap_or_default()
                    placeholder="Amount, note, or entry ID" /></label>
                <label>"Metric"<select name="metric"><option value="">"All metrics"</option>{metric_options}</select></label>
                <label>"Source"<input name="source" maxlength="64" value=filters.source.unwrap_or_default() placeholder="manual" /></label>
                <label>"Language"<input name="language" maxlength="35" value=filters.language.unwrap_or_default() placeholder="ja" /></label>
                <label>"From (UTC)"<input name="from" type="date" value=filters.from.unwrap_or_default() /></label>
                <label>"Before (UTC)"<input name="to" type="date" value=filters.to.unwrap_or_default() /></label>
                <button class="button" type="submit" data-filter-submit="">"Filter"</button>
                <a href="/entries#entries">"Clear filters"</a>
            </form>
            <div id="entry-results">
            {if no_entries {
                view! { <p class="muted">"No entries match these filters."</p> }.into_any()
            } else {
                view! { <div class="table-wrap"><table>
                    <thead><tr><th>"Entry"</th><th>"Amount"</th><th>"Time (UTC)"</th><th>"Actions"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table></div> }.into_any()
            }}
            {(previous.is_some() || next.is_some()).then(|| view! {
                <nav class="pagination" aria-label="Entry pages">
                    {previous.map(|url| view! { <a class="button" href=url>"Previous"</a> })}
                    {next.map(|url| view! { <a class="button" href=url>"Next"</a> })}
                </nav>
            })}
            </div>
        </section>
    }
}
