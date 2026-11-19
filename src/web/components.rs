use axum::response::Html;
use leptos::prelude::*;
use rust_decimal::Decimal;

use crate::{
    auth::Profile,
    learning::{Event, Total},
};

pub fn frame(title: &str, theme: &str, body: impl IntoView) -> Html<String> {
    let page = view! {
        <html lang="en" data-theme=theme.to_owned()>
            <head>
                <meta charset="utf-8" />
                <meta name="viewport" content="width=device-width, initial-scale=1" />
                <title>{format!("{title} | Shinchoku")}</title>
                <link rel="stylesheet" href="/assets/style.css" />
                <script src="/assets/ui.js"></script>
            </head>
            <body>{body}</body>
        </html>
    };
    Html(format!("<!doctype html>{}", page.to_html()))
}

pub fn icon(name: &'static str) -> impl IntoView {
    view! {
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75"
            stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class="icon">
            <use href=format!("/assets/icons.svg#{name}") />
        </svg>
    }
}

fn nav_link(
    path: &'static str,
    symbol: &'static str,
    label: &'static str,
    active: bool,
) -> impl IntoView {
    view! {
        <a href=path aria-label=label aria-current=active.then_some("page") title=label>
            {icon(symbol)}<span>{label}</span>
        </a>
    }
}

pub fn wordmark() -> impl IntoView {
    view! { <strong class="wordmark" lang="ja" aria-hidden="true">"進捗"</strong> }
}

pub fn shell(user: &Profile, page: &str, title: &str, content: impl IntoView) -> Html<String> {
    let body = view! {
        <a class="skip-link" href="#content">"Skip to content"</a>
        <aside class="sidebar" aria-label="Sidebar">
            <a class="brand" href="/" aria-label="Shinchoku" title="Shinchoku">{wordmark()}<span>"Shinchoku"</span></a>
            <nav class="nav" aria-label="Main navigation">
                {nav_link("/", "layout-dashboard", "Dashboard", page == "dashboard")}
                {nav_link("/data", "list", "Learning data", page == "data")}
                {nav_link("/private-logs", "lock", "Private logs", page == "private-logs")}
                {nav_link("/leaderboard", "chart-line", "Leaderboard", page == "leaderboard")}
                {nav_link("/telemetry", "activity", "Telemetry", page == "telemetry")}
                {nav_link("/settings/profile", "settings", "Settings", page == "settings")}
                {user.is_admin.then(|| nav_link("/admin", "users", "Administration", page == "admin"))}
            </nav>
            <div class="sidebar-footer">
                <nav class="nav" aria-label="Help">
                    {nav_link("/docs/usage", "book-open", "Documentation", page == "docs")}
                </nav>
                <form method="post" action="/logout">
                    <button type="submit" aria-label="Sign out" title="Sign out">{icon("log-out")}<span>"Sign out"</span></button>
                </form>
                <small class="version">{concat!("v", env!("CARGO_PKG_VERSION"))}</small>
            </div>
        </aside>
        <div class="workspace">
            <header class="topbar">
                <span class="topbar-title">{title.to_owned()}</span>
            </header>
            <main class="content" id="content">{content}</main>
        </div>
    };
    frame(title, &user.theme, body)
}

pub fn heading(title: &str, subtitle: &str) -> impl IntoView + use<> {
    view! {
        <header class="page-heading">
            <h1>{title.to_owned()}</h1>
            <p>{subtitle.to_owned()}</p>
        </header>
    }
}

pub fn amount(value: Option<Decimal>, unit: &str) -> String {
    let Some(value) = value else {
        return "No data".into();
    };
    let value = value.normalize();
    match unit {
        "hours" => format!("{value} h"),
        "percentage" => format!("{value}%"),
        _ => {
            let digits = value.to_string();
            let mut grouped = String::new();
            for (i, digit) in digits.chars().enumerate() {
                if i > 0 && (digits.len() - i).is_multiple_of(3) {
                    grouped.push(',');
                }
                grouped.push(digit);
            }
            grouped
        }
    }
}

pub fn totals_table(totals: Vec<Total>) -> impl IntoView {
    let rows = totals.into_iter().map(|metric| view! {
        <tr><th scope="row">{metric.label}</th><td><code>{metric.key}</code></td><td>{amount(metric.value, &metric.unit)}</td><td>{metric.events}</td></tr>
    }).collect_view();
    view! {
        <div class="table-wrap"><table>
            <thead><tr><th>"Metric"</th><th>"API key"</th><th>"Total"</th><th>"Events"</th></tr></thead>
            <tbody>{rows}</tbody>
        </table></div>
    }
}

pub fn event_table(events: Vec<Event>, totals: &[Total]) -> impl IntoView + use<> {
    if events.is_empty() {
        return view! { <p class="empty">"No learning events match this view."</p> }.into_any();
    }
    let rows = events
        .into_iter()
        .map(|event| {
            let metric = totals.iter().find(|total| total.key == event.metric);
            let label = metric.map_or_else(|| event.metric.clone(), |metric| metric.label.clone());
            let unit = metric.map_or("count", |metric| metric.unit.as_str());
            let date = event.occurred_at.format("%d %b %Y, %H:%M").to_string();
            view! {
                <tr><th scope="row">{label}</th><td>{amount(Some(event.amount), unit)}</td>
                    <td><code>{event.source}</code></td><td>{event.language}</td>
                    <td><time datetime=event.occurred_at.to_rfc3339()>{date}</time></td></tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-wrap"><table>
            <thead><tr><th>"Metric"</th><th>"Amount"</th><th>"Source"</th><th>"Language"</th><th>"Time (UTC)"</th></tr></thead>
            <tbody>{rows}</tbody>
        </table></div>
    }.into_any()
}
