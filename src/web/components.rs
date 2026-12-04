use aikyatchi::{
    Button, ButtonType, ButtonVariant, EmptyState, Link, LogOptions, NavItem, NavList, Table,
    ThemeId, Tooltip, UnderlineNav,
};

use leptos::prelude::*;
use rust_decimal::Decimal;

use super::styles::Page;

use crate::{
    auth::Profile,
    learning::{Event, Total},
};

pub fn frame(title: &str, theme: &str, body: impl IntoView) -> Page {
    let theme_id = theme.parse::<ThemeId>().unwrap_or_default();
    let page = view! {
        <html lang="en" class="ak-ui" data-ak-theme=theme_id.key()>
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
                <link rel="stylesheet" href="/assets/aikyatchi.css" />
                <link rel="stylesheet" href="/assets/style.css" />
                <script type="module" src="/assets/aikyatchi.js"></script>
                <script src="/assets/ui.js"></script>
                <script defer src="/assets/log-credentials.js"></script>
            </head>
            <body>{body}</body>
        </html>
    };
    Page(format!("<!doctype html>{}", page.to_html()))
}

pub fn icon(name: &'static str) -> impl IntoView {
    view! {
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75"
            stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class="icon">
            <use href=format!("/assets/icons.svg#{name}") />
        </svg>
    }
}

pub fn wordmark() -> impl IntoView {
    view! { <strong class="wordmark" lang="ja" aria-hidden="true">"進捗"</strong> }
}

pub fn shell(user: &Profile, page: &str, title: &str, content: impl IntoView) -> Page {
    let mut navigation = vec![
        NavItem::new("dashboard", "Dashboard", "/")
            .with_icon(|| icon("layout-dashboard").into_any()),
        NavItem::new("data", "Learning data", "/data").with_icon(|| icon("list").into_any()),
        NavItem::new("entries", "Entries", "/entries").with_icon(|| icon("square-pen").into_any()),
        NavItem::new("leaderboard", "Leaderboard", "/leaderboard")
            .with_icon(|| icon("trophy").into_any()),
        NavItem::new("telemetry", "Telemetry", "/telemetry")
            .with_icon(|| icon("activity").into_any()),
        NavItem::new("settings", "Settings", "/settings/profile")
            .with_icon(|| icon("settings").into_any()),
    ];
    if user.is_admin {
        navigation.push(
            NavItem::new("admin", "Administration", "/admin")
                .with_icon(|| icon("users").into_any()),
        );
    }
    let display_name = user.display_name.clone();
    let help = NavItem::new("docs", "Documentation", "/docs/usage")
        .with_icon(|| icon("book-open").into_any());
    let body = view! {
        <a class="skip-link" href="#content">"Skip to content"</a>
        <aside class="sidebar" id="sidebar" aria-label="Sidebar">
            <a class="brand" href="/" aria-label="Shinchoku" title="Shinchoku">{wordmark()}<span>"Shinchoku"</span></a>
            <NavList items=navigation current=page.to_owned() label="Main navigation" />
            <div class="sidebar-footer">
                <NavList items=vec![help] current=page.to_owned() label="Help" />
                <form method="post" action="/logout">
                    <Button kind=ButtonType::Submit variant=ButtonVariant::Ghost class="sign-out"
                        icon=|| view! { {icon("log-out")} }><span>"Sign out"</span></Button>
                </form>
            </div>
        </aside>
        <div class="workspace">
            <header class="topbar">
                <div class="topbar-location">
                    <Tooltip id="sidebar-toggle-tip" text="Show or hide navigation" class="sidebar-tooltip">
                        <button type="button" class="ak-button sidebar-toggle" data-variant="ghost" data-icon-only=""
                            aria-controls="sidebar" aria-expanded="false" aria-label="Toggle sidebar">
                            {icon("panel-left")}
                        </button>
                    </Tooltip>
                    <span class="topbar-title">{title.to_owned()}</span>
                </div>
                <Link class="account-link" href="/settings/profile">
                    {icon("user-round")}<span>{display_name}</span>
                </Link>
            </header>
            <main class="content" id="content" tabindex="-1">{content}</main>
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
        <Table label="Metric totals" head=|| view! {
            <tr><th scope="col">"Metric"</th><th scope="col">"API key"</th><th scope="col">"Total"</th><th scope="col">"Events"</th></tr>
        }>
            {rows}
        </Table>
    }
}

pub fn event_table(events: Vec<Event>, totals: &[Total]) -> impl IntoView + use<> {
    if events.is_empty() {
        return view! { <EmptyState title="No learning events match this view." /> }.into_any();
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
        <Table label="Learning events" head=|| view! {
            <tr><th scope="col">"Metric"</th><th scope="col">"Amount"</th><th scope="col">"Source"</th><th scope="col">"Language"</th><th scope="col">"Time (UTC)"</th></tr>
        }>
            {rows}
        </Table>
    }.into_any()
}

#[component]
pub fn AnimatedResults(#[prop(into)] id: String, children: Children) -> impl IntoView {
    // The library can animate any mounted log container using these hooks.
    view! {
        <div id=id class="ak-log" data-ak-log=LogOptions::default().animation_ms.to_string()>
            <div data-ak-log-content="">{children()}</div>
        </div>
    }
}

pub fn report_tabs(active: &str) -> impl IntoView + use<> {
    let links = vec![
        NavItem::new("/telemetry", "Activity", "/telemetry")
            .with_icon(|| icon("activity").into_any()),
        NavItem::new(
            "/telemetry/immersion",
            "Anime immersion",
            "/telemetry/immersion",
        )
        .with_icon(|| icon("chart-line").into_any()),
        NavItem::new("/telemetry/mined", "Mined words", "/telemetry/mined")
            .with_icon(|| icon("book-open").into_any()),
    ];
    view! { <UnderlineNav items=links current=active.to_owned() label="Telemetry reports" /> }
}
