use axum::{
    extract::{Query, State},
    response::{IntoResponse, Response},
};
use leptos::prelude::*;
use serde_json::Value;

use super::{
    UiResult,
    components::{heading, shell},
    guard,
};
use crate::{
    App,
    auth::Web,
    immersion::{self, Bucket, Episode, Retention, Tally},
};

fn number(metadata: &Value, path: &str) -> Option<f64> {
    metadata
        .pointer(path)?
        .as_f64()
        .filter(|value| value.is_finite() && *value >= 0.0)
}

fn percentage(numerator: f64, denominator: f64) -> String {
    if denominator > 0.0 {
        format!("{:.0}%", 100.0 * numerator / denominator)
    } else {
        "—".into()
    }
}

pub async fn dashboard(
    State(app): State<App>,
    Web(identity): Web,
    Query(scope): Query<immersion::Scope>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let report = immersion::report(&app.db, user.id, &scope).await?;
    let options = report
        .titles
        .into_iter()
        .map(|(key, title)| {
            let selected = scope.anime.as_ref() == Some(&key);
            view! { <option value=key selected=selected>{title}</option> }
        })
        .collect_view();
    let ordered = scope.anime.as_ref().is_some_and(|key| !key.is_empty());
    let empty = report.episodes.is_empty();
    let mut episodes = report.episodes;
    if ordered {
        episodes.sort_by_key(|episode| {
            (
                episode.metadata["season"].as_u64().unwrap_or(1),
                episode.metadata["episode"].as_u64(),
                episode.watch_number,
                episode.occurred_at,
            )
        });
    }
    let saturation = ordered.then(|| saturation(&episodes));

    let body = view! {
        {heading("Anime immersion", "Explore what you watched, what you encountered, and how you watched it.")}
        {super::components::report_tabs("/telemetry/immersion")}
        <section class="panel padded">
            <form class="filter-grid" action="/telemetry/immersion" data-auto-submit="" data-live-filter="immersion-results">
                <label>"Anime"<select name="anime"><option value="">"All titles"</option>{options}</select></label>
                <label>"Free-flow chart"<select name="period">
                    <option value="week" selected=scope.period() == "week">"Weekly"</option>
                    <option value="month" selected=scope.period() == "month">"Monthly"</option>
                </select></label>
                <button class="button" type="submit" data-filter-submit="">"Apply"</button>
            </form>
        </section>
        <div class="results-grid" id="immersion-results">
        {empty.then(|| view! { <p class="panel empty">"No completed watches in this view."</p> })}
        {free_flow(report.trend)}
        {saturation}
        <section class="panel">
            <div class="section-heading"><div>
                <h2>{if ordered { "Vocabulary and pauses across episodes" } else { "Recent completed watches" }}</h2>
                <p>"Subtitle word coverage uses reviewed Anki headwords at the time of viewing."</p>
            </div></div>
            <div class="table-wrap"><table>
                <thead><tr><th>"Episode"</th><th>"Watch"</th><th>"Completed (UTC)"</th><th>"Free-flow"</th>
                    <th>"Unfamiliar words"</th><th>"Pauses per hour"</th></tr></thead>
                <tbody>{episodes.into_iter().map(episode_row).collect_view()}</tbody>
            </table></div>
        </section>
        {anki_retention(report.retention)}
        <section class="panel padded">
            <h2>"Kanji seen in subtitles"</h2>
            <p class="muted">"Lighter tiles mark more frequent characters. Hover or focus a tile for its count."</p>
            {kanji_grid(report.kanji)}
        </section>
        <div class="insights">
            {tally("Speech style markers", "Counts of viewed cues with matching endings. Fictional speech often mixes styles.", report.styles, false)}
            {tally("Voice actor dialogue", "Hours estimated from viewed subtitle cues with an unambiguous AniList speaker match.", report.actors, true)}
        </div>
        <section class="panel">
            <div class="section-heading"><div><h2>"Mining by time of day"</h2>
                <p>"Mined words per active viewing hour over the last 90 days, grouped by the Miiru device's local clock."</p></div></div>
            <div class="table-wrap"><table><thead><tr><th>"Hour"</th><th>"Watch time"</th><th>"Words mined"</th><th>"Words per hour"</th></tr></thead>
            <tbody>{report.hours.into_iter().map(|row| {
                let hours = row.active_ms / 3_600_000.0;
                view! { <tr><th scope="row">{format!("{:0>2}:00", row.label)}</th><td>{format!("{hours:.2} h")}</td>
                    <td>{row.mined}</td><td>{if hours > 0.0 { format!("{:.1}", row.mined as f64 / hours) } else { "—".into() }}</td></tr> }
            }).collect_view()}</tbody></table></div>
        </section>
        </div>
    };
    Ok(shell(&user, "telemetry", "Anime immersion", body).into_response())
}

fn saturation(episodes: &[Episode]) -> impl IntoView + use<> {
    let points: Vec<_> = episodes
        .iter()
        .filter_map(|episode| {
            if episode.watch_number != 1 {
                return None;
            }
            let season = episode.metadata["season"].as_u64().unwrap_or(1);
            let episode_number = episode.metadata["episode"].as_u64()?;
            let data = &episode.metadata["observation"];
            let words = number(data, "/content_words").unwrap_or_default();
            let unknown = number(data, "/known_words")
                .filter(|known| words > 0.0 && *known <= words)
                .map(|known| (words - known) / words * 100.0);
            let hours = number(data, "/active_ms").unwrap_or_default() / 3_600_000.0;
            let pauses = number(data, "/pauses")
                .filter(|_| hours > 0.0)
                .map(|pauses| pauses / hours);
            Some((format!("S{season} E{episode_number}"), unknown, pauses))
        })
        .collect();
    let unfamiliar = points
        .iter()
        .map(|(label, unknown, _)| (label.as_str(), *unknown))
        .collect::<Vec<_>>();
    let pauses = points
        .iter()
        .map(|(label, _, pauses)| (label.as_str(), *pauses))
        .collect::<Vec<_>>();
    let pause_maximum = pauses
        .iter()
        .filter_map(|(_, value)| *value)
        .fold(1.0, f64::max);
    let unfamiliar = curve(
        "yellow",
        "Unfamiliar subtitle words (%)",
        &unfamiliar,
        100.0,
    );
    let pauses = curve(
        "blue",
        "Pauses per active hour",
        &pauses,
        pause_maximum.ceil(),
    );
    view! {
        <section class="panel padded">
            <h2>"Vocabulary saturation"</h2>
            <p class="muted">"First recorded watches in episode order. Unfamiliar words are subtitle tokens absent from your reviewed Anki headwords at the time."</p>
            <div class="insights">{unfamiliar}{pauses}</div>
        </section>
    }
}

fn curve(
    color: &'static str,
    label: &'static str,
    points: &[(&str, Option<f64>)],
    maximum: f64,
) -> impl IntoView + use<> {
    let mut path = String::new();
    let mut connected = false;
    let span = points.len().saturating_sub(1).max(1) as f64;
    let dots = points.iter().enumerate().filter_map(|(i, (name, value))| {
        let Some(value) = value else { connected = false; return None; };
        let x = 38.0 + i as f64 * 282.0 / span;
        let y = 94.0 - value / maximum * 82.0;
        let command = if connected { 'L' } else { 'M' };
        connected = true;
        path.push_str(&format!("{command}{x:.2},{y:.2} "));
        Some(view! { <circle class="chart-bar" cx=x cy=y r="3"><title>{format!("{name} · {value:.1}")}</title></circle> })
    }).collect_view();
    let first = points.first().map(|(name, _)| (*name).to_owned());
    let last = (points.len() > 1)
        .then(|| points.last().map(|(name, _)| (*name).to_owned()))
        .flatten();
    let empty = path.is_empty();
    let fallback = view! {
                <svg class="chart" viewBox="0 0 332 120" role="img" aria-label=label>
                    <path class="chart-grid" d="M32 12H324 M32 53H324 M32 94H324" />
                    <text class="chart-label" x="26" y="15" text-anchor="end">{format!("{maximum:.0}")}</text>
                    <text class="chart-label" x="26" y="97" text-anchor="end">"0"</text>
                    <path class="chart-line" d=path fill="none" />{dots}
                    <text class="chart-label" x="38" y="113">{first}</text>
                    <text class="chart-label" x="324" y="113" text-anchor="end">{last}</text>
                </svg>
    };
    let plot = super::charts::plot(
        super::charts::Plot {
            kind: "line",
            label,
            unit: if color == "yellow" {
                "percentage"
            } else {
                "count"
            },
            labels: points.iter().map(|(date, _)| (*date).to_owned()).collect(),
            values: points.iter().map(|(_, value)| *value).collect(),
            ceiling: Some(maximum),
            checkpoints: vec![],
            details: vec![],
            color,
        },
        fallback,
    );
    view! {
        <div class="compact-plot"><h3>{label}</h3>
            {if empty { view! { <p class="muted">"No samples yet."</p> }.into_any() } else { plot.into_any() }}
        </div>
    }
}

fn episode_row(episode: Episode) -> impl IntoView {
    let session_link = format!("/telemetry/{}", episode.id);
    let data = &episode.metadata;
    let title = data["anime_title"].as_str().unwrap_or("Anime");
    let title = data["episode"]
        .as_u64()
        .map_or_else(|| title.to_owned(), |n| format!("{title} · Episode {n}"));
    let anime = data["anime_key"].as_str().unwrap_or_default();
    let link = format!(
        "/telemetry/immersion?{}",
        serde_urlencoded::to_string([("anime", anime)]).unwrap_or_default()
    );
    let observed = |key| number(&data["observation"], key).unwrap_or_default();
    let flow = percentage(observed("/uninterrupted_cues"), observed("/viewed_cues"));
    let pauses = observed("/pauses");
    let hours = observed("/active_ms") / 3_600_000.0;
    let total = observed("/content_words");
    let unknown = number(&data["observation"], "/known_words")
        .filter(|known| *known <= total && total > 0.0)
        .map_or("—".into(), |known| {
            format!(
                "{} ({:.0}/{total:.0})",
                percentage(total - known, total),
                total - known
            )
        });
    view! {
        <tr>
            <th scope="row"><a href=link>{title}</a></th>
            <td>{if episode.watch_number == 1 { "First recorded".into() } else { format!("Rewatch {}", episode.watch_number - 1) }}</td>
            <td><a href=session_link>{episode.occurred_at.format("%d %b %Y").to_string()}</a></td>
            <td>{flow}</td><td>{unknown}</td>
            <td>{if hours > 0.0 { format!("{:.1} ({pauses:.0})", pauses / hours) } else { "—".into() }}</td>
        </tr>
    }
}

fn anki_retention(snapshots: Vec<Retention>) -> impl IntoView {
    let totals = snapshots.first().map(|row| {
        let (remembered, reviews) = (row.total_remembered, row.total_reviews);
        format!(
            "{} ({remembered}/{reviews} reviews)",
            percentage(remembered as f64, reviews as f64)
        )
    });
    let rows = snapshots
        .into_iter()
        .map(|row| {
            let anime = row.metadata["anime_title"].as_str().unwrap_or("Anime");
            let title = row.metadata["episode"].as_u64().map_or_else(
                || anime.to_owned(),
                |episode| format!("{anime} · Episode {episode}"),
            );
            let score = percentage(row.remembered as f64, row.reviews as f64);
            view! { <tr><th scope="row">{title}</th><td>{score}</td><td>{row.reviews}</td></tr> }
        })
        .collect_view();
    view! {
        <section class="panel">
            <div class="section-heading"><div><h2>"Anki retention"</h2>
                <p>"Graded review answers after the card was mined. Use Sync Anki retention in Miiru to refresh this report."</p></div>
                {totals.clone().map(|totals| view! { <strong>{totals}</strong> })}
            </div>
            {totals.is_some().then(|| view! {
                <div class="table-wrap"><table>
                    <thead><tr><th>"Episode"</th><th>"Remembered"</th><th>"Reviews"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table></div>
            })}
        </section>
    }
}

fn free_flow(points: Vec<Bucket>) -> impl IntoView {
    let points: Vec<_> = points
        .into_iter()
        .filter(|point| point.viewed > 0.0)
        .collect();
    if points.is_empty() {
        return view! {
            <section class="panel padded">
                <h2>"Free-flow viewing"</h2>
                <p class="muted">"No subtitle viewing samples yet."</p>
            </section>
        }
        .into_any();
    }
    let bars = points.iter().map(|point| {
        let score = 100.0 * point.uninterrupted.min(point.viewed) / point.viewed;
        view! { <li><time datetime=point.label.clone()>{point.label.clone()}</time>
            <meter min="0" max="100" value=score aria-label="Free-flow subtitle lines">{format!("{score:.0}%")}</meter>
            <span>{format!("{score:.0}% · {:.0} lines", point.viewed)}</span></li> }
    }).collect_view();
    let plot = super::charts::plot(
        super::charts::Plot {
            kind: "line",
            label: "Free-flow viewing",
            unit: "percentage",
            labels: points.iter().map(|point| point.label.clone()).collect(),
            values: points
                .iter()
                .map(|point| Some(100.0 * point.uninterrupted.min(point.viewed) / point.viewed))
                .collect(),
            ceiling: Some(100.0),
            checkpoints: vec![],
            details: points
                .iter()
                .map(|point| format!("{:.0} viewed lines", point.viewed))
                .collect(),
            color: "blue",
        },
        view! { <ol class="immersion-bars">{bars}</ol> },
    );
    view! { <section class="panel padded">
        <h2>"Free-flow viewing"</h2>
        <p class="muted">"Share of viewed subtitle lines completed without a pause, rewind or mining action. Periods use UTC."</p>
        {plot}
    </section> }.into_any()
}

fn kanji_grid(kanji: Vec<Tally>) -> impl IntoView {
    let maximum = kanji
        .first()
        .map_or(1.0, |cell| cell.amount)
        .ln_1p()
        .max(1.0);
    view! { <ul class="kanji-grid">
        {kanji.into_iter().filter(|cell| cell.label.chars().count() == 1).map(|cell| {
            let intensity = (5.0 * cell.amount.ln_1p() / maximum).round() as u8;
            let label = format!("{} · {:.0} occurrences", cell.label, cell.amount);
            view! { <li tabindex="0" title=label.clone() aria-label=label data-intensity=intensity lang="ja">{cell.label}</li> }
        }).collect_view()}
    </ul> }
}

fn tally(
    title: &'static str,
    description: &'static str,
    rows: Vec<Tally>,
    hours: bool,
) -> impl IntoView {
    view! { <section class="panel padded"><h2>{title}</h2><p class="muted">{description}</p>
        <dl class="immersion-tally">{rows.into_iter().map(|row| view! {
            <div><dt>{row.label.replace("feminine_marker", "Feminine-coded").replace('_', " ")}</dt>
            <dd>{if hours { format!("{:.3} h", row.amount / 3_600_000.0) } else { format!("{:.0}", row.amount) }}</dd></div>
        }).collect_view()}</dl>
    </section> }
}

pub async fn mining(
    State(app): State<App>,
    Web(identity): Web,
    Query(mut search): Query<immersion::MiningSearch>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let q = search.q.clone().unwrap_or_default();
    let offset = search.offset.unwrap_or_default();
    search.max = Some(25);
    let page = immersion::mining(&app.db, user.id, search).await?;
    let link = |offset: i64| {
        format!(
            "/telemetry/mined?{}",
            serde_urlencoded::to_string([("q", q.clone()), ("offset", offset.to_string())])
                .unwrap_or_default()
        )
    };
    let previous = (offset > 0).then(|| link((offset - 25).max(0)));
    let next = page.next_offset.map(link);
    let empty = page.events.is_empty();
    let rows = page.events.into_iter().map(|row| {
        let sentence = row.metadata["sentence"].as_str().unwrap_or_default().to_owned();
        let source = row.metadata["source_url"].as_str().filter(|url| url.starts_with("http://") || url.starts_with("https://")).map(str::to_owned);
        let episode = row.metadata["anime_title"].as_str().or_else(|| row.resource.as_ref()?.get("title")?.as_str()).unwrap_or_default().to_owned();
        view! { <tr>
            <th scope="row">{row.term}<small class="entry-note">{sentence}</small></th>
            <td>{episode}{source.map(|url| view! { <small class="entry-note"><a href=url>"Open in Miiru"</a></small> })}</td>
            <td>{row.later_encounters}</td><td>{row.later_titles}</td>
        </tr> }
    }).collect_view();
    let body = view! {
        {heading("Mined words", "Find terms, example sentences and exact Miiru source links.")}
        {super::components::report_tabs("/telemetry/mined")}
        <section class="panel padded"><form class="filter-grid" action="/telemetry/mined" data-auto-submit="" data-live-filter="mined-results">
            <label>"Word, phrase or exact source link"<input type="search" name="q" value=q maxlength="1200" data-live-search="" /></label>
            <button type="submit" class="button" data-filter-submit="">"Search"</button>
        </form></section>
        <section class="panel" id="mined-results">
            <div class="section-heading"><p>"Encounters count exact subtitle tokens from later completed watches of other titles."</p></div>
            {empty.then(|| view! { <p class="empty">"No mined words match this search."</p> })}
            <div class="table-wrap"><table><thead><tr><th>"Term"</th><th>"Source"</th><th>"Later occurrences"</th><th>"Other titles"</th></tr></thead>
            <tbody>{rows}</tbody></table></div>
            <nav class="pagination" aria-label="Mined word pages">
                {previous.map(|url| view! { <a class="button" href=url>"Previous"</a> })}
                {next.map(|url| view! { <a class="button" href=url>"Next"</a> })}
            </nav>
        </section>
    };
    Ok(shell(&user, "telemetry", "Mined words", body).into_response())
}
