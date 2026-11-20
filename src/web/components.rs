use aikyatchi::{
    Button, ButtonSize, ButtonType, ButtonVariant, Counter, CounterOptions, EmptyState, Link,
    LogEntry, LogOptions, LogView, NavItem, NavList, Section, Table, Tone, UnderlineNav,
};
use axum::response::Html;
use leptos::prelude::*;
use rust_decimal::{Decimal, prelude::ToPrimitive};

use crate::{
    auth::Profile,
    learning::{self, Event, Total},
};

pub fn frame(title: &str, theme: &str, body: impl IntoView) -> Html<String> {
    let theme_id = theme.parse::<aikyatchi::ThemeId>().unwrap_or_default();
    let page = view! {
        <html lang="en" class="ak-ui" data-theme=theme.to_owned() data-ak-theme=theme_id.key()>
            <head>
                <meta charset="utf-8" />
                <meta name="viewport" content="width=device-width, initial-scale=1" />
                <meta name="color-scheme" content=match theme_id.mode() {
                    "Automatic" => "light dark",
                    "Light" => "light",
                    _ => "dark",
                } />
                <title>{format!("{title} | Shinchoku")}</title>
                <link rel="icon" type="image/svg+xml" href="/assets/favicon.svg" />
                <link rel="stylesheet" href="/assets/aikyatchi.css" />
                <link rel="stylesheet" href="/assets/style.css" />
                <script type="module" src="/assets/aikyatchi.js"></script>
                <script type="module" src="/assets/ui.js"></script>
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

pub fn icon_any(name: &'static str) -> AnyView {
    icon(name).into_any()
}

pub fn wordmark() -> impl IntoView {
    view! { <strong class="wordmark" lang="ja" aria-hidden="true">"進捗"</strong> }
}

pub fn shell(user: &Profile, page: &str, title: &str, content: impl IntoView) -> Html<String> {
    let mut main_items = vec![
        NavItem::new("dashboard", "Dashboard", "/").with_icon(|| icon_any("layout-dashboard")),
        NavItem::new("data", "Learning data", "/data").with_icon(|| icon_any("list")),
        NavItem::new("entries", "Entries", "/entries").with_icon(|| icon_any("square-pen")),
        NavItem::new("leaderboard", "Leaderboard", "/leaderboard").with_icon(|| icon_any("trophy")),
        NavItem::new("telemetry", "Telemetry", "/telemetry").with_icon(|| icon_any("activity")),
        NavItem::new("settings", "Settings", "/settings/profile")
            .with_icon(|| icon_any("settings")),
    ];
    if user.is_admin {
        main_items.push(
            NavItem::new("admin", "Administration", "/admin").with_icon(|| icon_any("users")),
        );
    }
    let help_items = vec![
        NavItem::new("docs", "Documentation", "/docs/usage").with_icon(|| icon_any("book-open")),
    ];
    let display_name = user.display_name.clone();
    let title_owned = title.to_owned();
    let reveal_content = matches!(page, "dashboard" | "data");
    let body = view! {
        <a class="skip-link" href="#content">"Skip to content"</a>
        <aside class="sidebar" id="sidebar" aria-label="Sidebar">
            <a class="brand" href="/" aria-label="Shinchoku" title="Shinchoku">{wordmark()}<span>"Shinchoku"</span></a>
            <NavList class="nav" label="Main navigation" items=main_items current=page.to_owned() />
            <div class="sidebar-footer">
                <NavList class="nav" label="Help" items=help_items current=page.to_owned() />
                <form method="post" action="/logout">
                    <Button variant=ButtonVariant::Ghost kind=ButtonType::Submit
                        class="sidebar-signout"
                        accessible_label="Sign out"
                        icon=|| icon("log-out")>
                        <span>"Sign out"</span>
                    </Button>
                </form>
            </div>
        </aside>
        <div class="workspace">
            <header class="topbar">
                <div class="topbar-location">
                    <button type="button" class="ak-button sidebar-toggle" data-variant="ghost" data-size="sm" data-icon-only=""
                        aria-controls="sidebar" aria-expanded="false" aria-label="Toggle sidebar" title="Toggle sidebar">
                        <span class="ak-button-icon" aria-hidden="true">{icon("panel-left")}</span>
                    </button>
                    <span class="topbar-title">{title_owned}</span>
                </div>
                <Link class="account-link" href="/settings/profile">
                    {icon("user-round")}<span>{display_name}</span>
                </Link>
            </header>
            <main class="content" id="content" tabindex="-1"
                data-reveal-content=reveal_content.then_some("")>{content}</main>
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

pub fn counter_for_decimal(value: Option<Decimal>, unit: &str) -> AnyView {
    let Some(decimal) = value else {
        return view! { <span class="muted">"No data"</span> }.into_any();
    };
    let normalized = decimal.round_dp(2).normalize();
    let decimals = normalized.scale().min(2) as u8;
    let f_val = normalized.to_f64().unwrap_or(0.0);
    let options = match unit {
        "hours" => CounterOptions {
            decimals,
            grouping: Some(','),
            suffix: " h".into(),
            ..Default::default()
        },
        "percentage" => CounterOptions {
            decimals,
            suffix: "%".into(),
            ..Default::default()
        },
        _ => CounterOptions {
            decimals: 0,
            grouping: Some(','),
            ..Default::default()
        },
    };
    view! { <Counter value=f_val options=options /> }.into_any()
}

pub fn totals_table(totals: Vec<Total>) -> impl IntoView {
    let rows = totals
        .into_iter()
        .map(|metric| {
            view! {
                <tr>
                    <th scope="row">{metric.label}</th>
                    <td><code>{metric.key}</code></td>
                    <td data-align="end">{amount(metric.value, &metric.unit)}</td>
                    <td data-align="end">{metric.events}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table label="Metric totals"
            head=|| view! {
                <tr>
                    <th scope="col">"Metric"</th>
                    <th scope="col">"API key"</th>
                    <th scope="col" data-align="end">"Total"</th>
                    <th scope="col" data-align="end">"Events"</th>
                </tr>
            }>
            {rows}
        </Table>
    }
}

pub fn event_log_view(events: Vec<Event>, totals: &[Total]) -> impl IntoView + use<> {
    let entries: Vec<LogEntry> = events
        .into_iter()
        .map(|event| {
            let metric = totals.iter().find(|total| total.key == event.metric);
            let label = metric.map_or_else(|| event.metric.clone(), |metric| metric.label.clone());
            let unit = metric.map_or("count", |metric| metric.unit.as_str());
            let category = if unit == "percentage" {
                "Snapshot"
            } else if learning::is_checkpoint(&event.source, &event.metadata) {
                "Checkpoint"
            } else if event.metadata["baseline"].as_bool() == Some(true) {
                "Opening import"
            } else {
                "Addition"
            };
            let tone = if category == "Checkpoint" {
                Tone::Info
            } else {
                Tone::Success
            };
            let title = format!("{label} · {}", amount(Some(event.amount), unit));
            let mut entry = LogEntry::new(event.id.to_string(), title);
            entry.category = Some(category.into());
            entry.source = Some(format!("{} · {}", event.source, event.language));
            entry.time = Some(event.occurred_at.format("%d %b %Y, %H:%M").to_string());
            entry.datetime = Some(event.occurred_at.to_rfc3339());
            entry.detail = event.metadata["note"].as_str().map(str::to_owned);
            entry.tone = tone;
            entry
        })
        .collect();
    view! {
        <LogView entries=entries label="Recent activity"
            options=LogOptions {
                empty_title: "No learning events match this view.".into(),
                ..Default::default()
            } />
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
                <tr>
                    <th scope="row">{label}</th>
                    <td data-align="end">{amount(Some(event.amount), unit)}</td>
                    <td><code>{event.source}</code></td>
                    <td>{event.language}</td>
                    <td data-nowrap=""><time datetime=event.occurred_at.to_rfc3339()>{date}</time></td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table label="Learning events"
            head=|| view! {
                <tr>
                    <th scope="col">"Metric"</th>
                    <th scope="col" data-align="end">"Amount"</th>
                    <th scope="col">"Source"</th>
                    <th scope="col">"Language"</th>
                    <th scope="col">"Time (UTC)"</th>
                </tr>
            }>
            {rows}
        </Table>
    }
    .into_any()
}

pub fn report_tabs(active: &str) -> impl IntoView + use<> {
    let items = vec![
        NavItem::new("/telemetry", "Activity", "/telemetry").with_icon(|| icon_any("activity")),
        NavItem::new(
            "/telemetry/immersion",
            "Anime immersion",
            "/telemetry/immersion",
        )
        .with_icon(|| icon_any("chart-line")),
        NavItem::new("/telemetry/mined", "Mined words", "/telemetry/mined")
            .with_icon(|| icon_any("book-open")),
    ];
    view! {
        <UnderlineNav class="report-tabs" label="Telemetry reports" items=items current=active.to_owned() />
    }
}

pub fn stat_section(
    title: String,
    symbol: Option<&'static str>,
    value: impl IntoView + 'static,
    counter_key: Option<String>,
) -> impl IntoView {
    view! {
        <Section class="stat-card">
            <div class="stat-heading">
                {symbol.map(icon)}
                <h2>{title}</h2>
            </div>
            <p class="stat-value" data-counter-key=counter_key>{value}</p>
        </Section>
    }
}

pub fn link_button(
    href: impl Into<String>,
    variant: ButtonVariant,
    size: ButtonSize,
    children: impl IntoView,
) -> impl IntoView {
    let variant_name = match variant {
        ButtonVariant::Primary => "primary",
        ButtonVariant::Secondary => "secondary",
        ButtonVariant::Outline => "outline",
        ButtonVariant::Ghost => "ghost",
        ButtonVariant::Danger => "danger",
    };
    let size_name = match size {
        ButtonSize::Small => "sm",
        ButtonSize::Medium => "md",
        ButtonSize::Large => "lg",
    };
    view! {
        <a href=href.into() class="ak-button" data-variant=variant_name data-size=size_name>
            {children}
        </a>
    }
}
