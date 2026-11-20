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
                <meta name="color-scheme" content=match theme {
                    "system" => "light dark",
                    "light" => "light",
                    _ => "dark",
                } />
                <title>{format!("{title} | Shinchoku")}</title>
                <link rel="icon" type="image/svg+xml" href="/assets/favicon.svg" />
                <link rel="stylesheet" href="/assets/style.css" />
                <script src="/assets/ui.js"></script>
                <script defer src="/assets/log-credentials.js"></script>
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
        <aside class="sidebar" id="sidebar" aria-label="Sidebar">
            <a class="brand" href="/" aria-label="Shinchoku" title="Shinchoku">{wordmark()}<span>"Shinchoku"</span></a>
            <nav class="nav" data-nav-indicator="main" aria-label="Main navigation">
                {nav_link("/", "layout-dashboard", "Dashboard", page == "dashboard")}
                {nav_link("/data", "list", "Learning data", page == "data")}
                {nav_link("/entries", "square-pen", "Entries", page == "entries")}
                {nav_link("/leaderboard", "trophy", "Leaderboard", page == "leaderboard")}
                {nav_link("/telemetry", "activity", "Telemetry", page == "telemetry")}
                {nav_link("/settings/profile", "settings", "Settings", page == "settings")}
                {user.is_admin.then(|| nav_link("/admin", "users", "Administration", page == "admin"))}
            </nav>
            <div class="sidebar-footer" data-nav-indicator="help">
                <nav class="nav" aria-label="Help">
                    {nav_link("/docs/usage", "book-open", "Documentation", page == "docs")}
                </nav>
                <form method="post" action="/logout">
                    <button type="submit" aria-label="Sign out" title="Sign out">{icon("log-out")}<span>"Sign out"</span></button>
                </form>

            </div>
        </aside>
        <div class="workspace">
            <header class="topbar">
                <div class="topbar-location">
                    <button type="button" class="button icon-button sidebar-toggle"
                        aria-controls="sidebar" aria-expanded="false" aria-label="Toggle sidebar" title="Toggle sidebar">
                        {icon("panel-left")}
                    </button>
                    <span class="topbar-title">{title.to_owned()}</span>
                </div>
                <a class="account-link" href="/settings/profile" title="Profile settings">
                    {icon("user-round")}<span>{user.display_name.clone()}</span>
                </a>
            </header>
            <main class="content" id="content" tabindex="-1"
                data-reveal-content=matches!(page, "dashboard" | "data").then_some("")>{content}</main>
            <p id="filter-status" class="filter-status" role="status"></p>
        </div>
    };
    frame(title, &user.theme, body)
}

pub fn heading(title: &str, subtitle: &str) -> impl IntoView + use<> {
    view! {
        <header class="page-heading">
            <h1>{title.to_owned()}</h1>
            {(!subtitle.is_empty()).then(|| view! { <p>{subtitle.to_owned()}</p> })}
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

pub fn report_tabs(active: &str) -> impl IntoView + use<> {
    let links = [
        ("/telemetry", "Activity", "activity"),
        ("/telemetry/immersion", "Anime immersion", "chart-line"),
        ("/telemetry/mined", "Mined words", "book-open"),
    ]
    .into_iter()
    .map(|(href, label, symbol)| nav_link(href, symbol, label, href == active))
    .collect_view();
    view! { <nav class="report-tabs" data-nav-indicator="telemetry" aria-label="Telemetry reports">{links}</nav> }
}
