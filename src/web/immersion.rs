use aikyatchi::{
    ChartAxis, ChartOptions, ChartPoint, EmptyState, Field, LineChart, PieChart, PieOptions,
    PieSlice, SearchInput, SearchOptions, Section, Table,
};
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
    <Section>
        <form class="filter-grid" action="/telemetry/immersion" data-auto-submit="" data-live-filter="immersion-results">
            <Field label="Anime"><select class="ak-input" name="anime"><option value="">"All titles"</option>{options}</select></Field>
            <Field label="Free-flow chart"><select class="ak-input" name="period">
                <option value="week" selected=scope.period() == "week">"Weekly"</option>
                <option value="month" selected=scope.period() == "month">"Monthly"</option>
            </select></Field>
            <button class="ak-button" data-variant="outline" type="submit" data-filter-submit="">"Apply"</button>
        </form>
    </Section>
    <div class="results-grid" id="immersion-results">
    {empty.then(|| view! { <EmptyState title="No completed watches in this view." /> })}
    {free_flow(report.trend)}
    {saturation}
    <Section>
        <div class="section-heading"><div>
            <h2>{if ordered { "Vocabulary and pauses across episodes" } else { "Recent completed watches" }}</h2>
            <p>"Subtitle word coverage uses reviewed Anki headwords at the time of viewing."</p>
        </div></div>
        <Table label="Episodes" head=|| view! {
            <tr><th scope="col">"Episode"</th><th scope="col">"Watch"</th><th scope="col">"Completed (UTC)"</th><th scope="col">"Free-flow"</th> <th scope="col">"Unfamiliar words"</th><th scope="col">"Pauses per hour"</th></tr>
        }>
            {episodes.into_iter().map(episode_row).collect_view()}
        </Table>
    </Section>
    {anki_retention(report.retention)}
    <Section>
        <h2>"Kanji seen in subtitles"</h2>
        <p class="muted">"Lighter tiles mark more frequent characters. Hover or focus a tile for its count."</p>
        {kanji_grid(report.kanji)}
    </Section>
    <div class="insights">
        {tally("Speech style markers", "Counts of viewed cues with matching endings. Fictional speech often mixes styles.", report.styles, false)}
        {tally("Voice actor dialogue", "Hours estimated from viewed subtitle cues with an unambiguous AniList speaker match.", report.actors, true)}
    </div>
    <Section>
        <div class="section-heading"><div><h2>"Mining by time of day"</h2>
            <p>"Mined words per active viewing hour over the last 90 days, grouped by the Miiru device's local clock."</p></div></div>
        <Table label="Viewing by hour" head=|| view! {
            <tr><th scope="col">"Hour"</th><th scope="col">"Watch time"</th>
                <th scope="col">"Words mined"</th><th scope="col">"Words per hour"</th></tr>
        }>
            {report.hours.into_iter().map(|row| {
                let hours = row.active_ms / 3_600_000.0;
                view! {
                    <tr><th scope="row">{format!("{:0>2}:00", row.label)}</th><td>{format!("{hours:.2} h")}</td>
                        <td>{row.mined}</td><td>{if hours > 0.0 { format!("{:.1}", row.mined as f64 / hours) } else { "—".into() }}</td></tr>
                }
            }).collect_view()}
        </Table>
    </Section>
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
    view! { <Section> <h2>"Vocabulary saturation"</h2> <p class="muted">"First recorded watches in episode order. Unfamiliar words are subtitle tokens absent from your reviewed Anki headwords at the time."</p> <div class="insights">{unfamiliar}{pauses}</div> </Section> }
}
fn curve(
    color: &'static str,
    label: &'static str,
    points: &[(&str, Option<f64>)],
    maximum: f64,
) -> impl IntoView + use<> {
    let points = points
        .iter()
        .map(|(date, value)| ChartPoint::new(*date, *date, *value))
        .collect::<Vec<_>>();
    let options = ChartOptions {
        height: 160,
        maximum: Some(maximum),
        x_axis: ChartAxis {
            title: None,
            ticks: 4,
        },
        color: if color == "yellow" {
            "var(--ak-warning)"
        } else {
            "var(--ak-accent)"
        }
        .into(),
        unit: if color == "yellow" { "%" } else { "" }.into(),
        empty_message: "No samples yet.".into(),
        ..Default::default()
    };
    view! { <div class="compact-plot"><h3>{label}</h3><LineChart label=label points=points options=options /></div> }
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
    view! { <tr> <th scope="row"><a href=link>{title}</a></th> <td>{if episode.watch_number == 1 { "First recorded".into() } else { format!("Rewatch {}", episode.watch_number - 1) }}</td> <td><a href=session_link>{episode.occurred_at.format("%d %b %Y").to_string()}</a></td> <td>{flow}</td><td>{unknown}</td> <td>{if hours > 0.0 { format!("{:.1} ({pauses:.0})", pauses / hours) } else { "—".into() }}</td> </tr> }
}
fn anki_retention(snapshots: Vec<Retention>) -> impl IntoView {
    let totals = snapshots.first().map(|row| {
        let (remembered, reviews) = (row.total_remembered, row.total_reviews);
        format!(
            "{} ({remembered}/{reviews} reviews)",
            percentage(remembered as f64, reviews as f64)
        )
    });
    let slices = snapshots.first().map(|row| {
        vec![
            PieSlice::new("remembered", "Remembered", row.total_remembered as f64),
            PieSlice::new(
                "forgotten",
                "Forgotten",
                (row.total_reviews - row.total_remembered) as f64,
            ),
        ]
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
        <Section>
            <div class="section-heading">
                <div>
                    <h2>"Anki retention"</h2>
                    <p>"Graded review answers after the card was mined. Use Sync Anki retention in Miiru to refresh this report."</p>
                </div>
                {totals.clone().map(|totals| view! { <strong>{totals}</strong> })}
            </div>
            {slices.map(|slices| view! {
                <PieChart label="Anki review outcomes" slices=slices
                    options=PieOptions {
                        hole: 0.62, precision: 0, size: "14rem".into(), ..Default::default()
                    } />
            })}
            {totals.is_some().then(|| view! {
                <Table label="Anki retention" head=|| view! {
                    <tr><th scope="col">"Episode"</th><th scope="col">"Remembered"</th><th scope="col">"Reviews"</th></tr>
                }>
                    {rows}
                </Table>
            })}
        </Section>
    }
}

fn free_flow(points: Vec<Bucket>) -> impl IntoView {
    let points: Vec<_> = points
        .into_iter()
        .filter(|point| point.viewed > 0.0)
        .collect();
    if points.is_empty() {
        return view! {
            <Section>
                <h2>"Free-flow viewing"</h2>
                <p class="muted">"No subtitle viewing samples yet."</p>
            </Section>
        }
        .into_any();
    }
    let points = points
        .into_iter()
        .map(|point| {
            let score = 100.0 * point.uninterrupted.min(point.viewed) / point.viewed;
            let mut entry = ChartPoint::new(point.label.clone(), point.label, score);
            entry.detail = Some(format!("{:.0} viewed lines", point.viewed));
            entry
        })
        .collect::<Vec<_>>();
    let options = ChartOptions {
        maximum: Some(100.0),
        unit: "%".into(),
        ..Default::default()
    };
    view! { <Section>
        <h2>"Free-flow viewing"</h2>
        <p class="muted">"Share of viewed subtitle lines completed without a pause, rewind or mining action. Periods use UTC."</p>
        <LineChart label="Free-flow viewing" points=points options=options />
    </Section> }.into_any()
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
    view! { <Section><h2>{title}</h2><p class="muted">{description}</p>
        <dl class="immersion-tally">{rows.into_iter().map(|row| view! {
            <div><dt>{row.label.replace("feminine_marker", "Feminine-coded").replace('_', " ")}</dt>
            <dd>{if hours { format!("{:.3} h", row.amount / 3_600_000.0) } else { format!("{:.0}", row.amount) }}</dd></div>
        }).collect_view()}</dl>
    </Section> }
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
        <Section>
            <SearchInput id="mined-search" label="Word, phrase or exact source link"
                action="/telemetry/mined" value=q class="filter-search"
                options=SearchOptions {
                    placeholder: "Search mined words".into(),
                    max_length: 1200,
                    max_recents: 0,
                    ..Default::default()
                }
                attr:data-live-filter="mined-results"
                fields=ToChildren::to_children(|| view! { <a href="/telemetry/mined">"Clear search"</a> })
            />
        </Section>
        <section class="ak-section" id="mined-results">
            <div class="section-heading"><p>"Encounters count exact subtitle tokens from later completed watches of other titles."</p></div>
            {empty.then(|| view! { <EmptyState title="No mined words match this search." /> })}
            <Table label="Mined words" head=|| view! {
                <tr><th scope="col">"Term"</th><th scope="col">"Source"</th><th scope="col">"Later occurrences"</th><th scope="col">"Other titles"</th></tr>
            }>
                {rows}
            </Table>
            <nav class="pagination" aria-label="Mined word pages">
                {previous.map(|url| view! { <a class="ak-button" data-variant="outline" href=url>"Previous"</a> })}
                {next.map(|url| view! { <a class="ak-button" data-variant="outline" href=url>"Next"</a> })}
            </nav>
        </section>
    };
    Ok(shell(&user, "telemetry", "Mined words", body).into_response())
}
