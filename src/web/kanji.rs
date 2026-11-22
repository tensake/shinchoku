use aikyatchi::{ButtonSize, PickerItem, Section, SegmentedPicker};
use leptos::prelude::*;

use crate::kanji::{Intervals, JOYO};

use super::components::icon;

const MATURITY: [(u32, &str); 5] = [
    (0, "Learning"),
    (1, "1–6 days"),
    (7, "7–20 days"),
    (21, "21–89 days"),
    (90, "90+ days"),
];

pub fn grid(mut intervals: Intervals, private: bool) -> impl IntoView {
    let joyo: Vec<_> = JOYO.chars().filter(|c| !c.is_whitespace()).collect();
    let total = joyo.len();
    let known = joyo.iter().filter(|c| intervals.contains_key(c)).count();
    let mature = joyo
        .iter()
        .filter(|c| intervals.get(c).is_some_and(|days| *days >= 21))
        .count();
    let mut cells: Vec<_> = joyo
        .into_iter()
        .map(|c| (c, intervals.remove(&c), false))
        .collect();
    let extras = intervals.len();
    cells.extend(intervals.into_iter().map(|(c, days)| (c, Some(days), true)));
    let legend = std::iter::once("Unseen").chain(MATURITY.map(|(_, label)| label))
        .enumerate().map(|(level, label)| view! {
            <li><span class="kanji-swatch" data-level=level aria-hidden="true"></span><span>{label}</span></li>
        }).collect_view();
    let tiles = cells.into_iter().map(|(character, days, extra)| {
        let level = days.map_or(0, |days| MATURITY.partition_point(|(minimum, _)| days >= *minimum));
        let description = match days {
            None => "Unseen".to_owned(),
            Some(0) => "Learning or relearning".to_owned(),
            Some(1) => "1-day interval".to_owned(),
            Some(days) => format!("{days}-day interval"),
        };
        let title = format!("{character} · {description}");
        view! {
            <li class="kanji-tile" title=title data-level=level
                data-days=days.map(i64::from).unwrap_or(-1) data-extra=extra.then_some("") hidden=extra>
                <span lang="ja" class="kanji-character">{character.to_string()}</span>
                <span class="visually-hidden">{format!(" — {description}")}</span>
            </li>
        }
    }).collect_view();
    let known_rate = format!("{:.1}%", 100.0 * known as f64 / total as f64);
    let stats = [
        ("Known kanji", (known + extras).to_string()),
        ("Jōyō coverage", format!("{known}/{total} ({known_rate})")),
        (
            "Mature Jōyō",
            format!(
                "{mature}/{total} ({:.1}%)",
                100.0 * mature as f64 / total as f64
            ),
        ),
        ("Other studied", extras.to_string()),
    ];
    view! {
        <Section class="kanji-panel">
            <header class="section-heading">
                <div><h2 id="kanji-grid">"Kanji grid"</h2><p>"Best review interval across your Anki kanji and vocabulary decks."</p></div>
                <button class="ak-button" data-variant="outline" type="button" data-kanji-export="" hidden>
                    {icon("download")}"Save PNG"
                </button>
            </header>
            {private.then(|| view! { <p class="muted">"Private logs are enabled. The grid shows previously synced maturity."</p> })}
            {(!private && known == 0 && extras == 0).then(|| view! {
                <p class="muted">"Sync a Japanese deck from the Shinchoku Anki add-on to fill in your grid."</p>
            })}
            <dl class="kanji-stats">
                {stats.into_iter().map(|(label, value)| view! { <div><dt>{label}</dt><dd>{value}</dd></div> }).collect_view()}
            </dl>
            <div class="kanji-controls" hidden>
                <SegmentedPicker name="kanji_sort" label="Sort kanji" selected="joyo" size=ButtonSize::Small items=vec![
                    PickerItem::new("joyo", "Jōyō order"),
                    PickerItem::new("maturity", "Maturity"),
                ] />
                {(extras > 0).then(|| view! {
                    <label class="inline-check"><input type="checkbox" data-kanji-extras="" />"Include other kanji"</label>
                })}
            </div>
            <ul class="kanji-legend" aria-label="Review interval legend">{legend}</ul>
            <div class="kanji-scroll" tabindex="0" role="region" aria-labelledby="kanji-grid">
                <ul class="kanji-tiles" role="list" aria-label="Kanji by review interval">{tiles}</ul>
            </div>
            <p class="muted" role="status" data-kanji-status="" hidden></p>
        </Section>
    }
}
