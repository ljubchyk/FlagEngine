use axum::{
    Form, Router,
    extract::{Path, Query, State},
    response::{Html, Redirect},
    routing::{get, post},
};
use serde::Deserialize;
use time::OffsetDateTime;

use crate::{
    app_error::AppError::{self, FlagNotFound},
    domain::{DomainEvent, EventPayload, Flag, FlagStatus},
    flag_repo::FlagFilter,
    http::AppState,
};

use maud::{DOCTYPE, Markup, PreEscaped, html};

const STYLES: &str = include_str!("../templates/styles.css");
const FLAGS_CSS: &str = ""; //include_str!("../templates/flags.css");
const FLAGS_JS: &str = include_str!("../templates/flags.js");
const NEW_CSS: &str = ""; //include_str!("../templates/new.css");
const ARCHIVE_CONFIRMATION_MSG: &str =
    "Archive this flag? It cannot be restored and the key cannot be reused.";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/admin", get(flags_page))
        .route("/admin/flags", post(create_flag))
        .route("/admin/flags/new", get(new_flag_page))
        .route("/admin/flags/{key}", get(flag_page))
        .route("/admin/flags/{key}/enable", post(enable_flag))
        .route("/admin/flags/{key}/disable", post(disable_flag))
        .route("/admin/flags/{key}/archive", post(archive_flag))
        .route("/admin/flags/{key}/audit", get(audit_flag_page))
}

fn format_utc(ms: i64) -> String {
    let Ok(dt) = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000) else {
        return ms.to_string();
    };

    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        dt.year(),
        u8::from(dt.month()),
        dt.day(),
        dt.hour(),
        dt.minute(),
    )
}

mod paths {
    pub fn flag(key: &str) -> String {
        format!("/admin/flags/{key}")
    }
    pub fn enable(key: &str) -> String {
        format!("/admin/flags/{key}/enable")
    }
    pub fn disable(key: &str) -> String {
        format!("/admin/flags/{key}/disable")
    }
    pub fn archive(key: &str) -> String {
        format!("/admin/flags/{key}/archive")
    }
    pub fn audit(key: &str) -> String {
        format!("/admin/flags/{key}/audit")
    }
    pub const NEW: &str = "/admin/flags/new";
}

struct FlagRow {
    flag: Flag,
    pub updated_at: String,
}

impl FlagRow {
    pub fn new(flag: Flag) -> Self {
        Self {
            updated_at: format_utc(flag.updated_at()),
            flag,
        }
    }

    pub fn key(&self) -> &str {
        self.flag.key()
    }

    pub fn is_archived(&self) -> bool {
        self.flag.is_archived()
    }

    pub fn can_enable(&self) -> bool {
        self.flag.can_enable()
    }

    pub fn can_disable(&self) -> bool {
        self.flag.can_disable()
    }

    pub fn can_archive(&self) -> bool {
        self.flag.can_archive()
    }

    pub fn filter(&self) -> &'static str {
        match self.flag.status() {
            FlagStatus::Enabled | FlagStatus::Disabled => "0",
            FlagStatus::Archived => "1",
        }
    }

    pub fn status_label(&self) -> &'static str {
        match self.flag.status() {
            FlagStatus::Enabled => "On",
            FlagStatus::Disabled => "Off",
            FlagStatus::Archived => "Archived",
        }
    }

    pub fn status_modifier(&self) -> &'static str {
        match self.flag.status() {
            FlagStatus::Enabled => "enabled",
            FlagStatus::Disabled => "disabled",
            FlagStatus::Archived => "archived",
        }
    }

    pub fn url(&self) -> String {
        paths::flag(self.key())
    }
    pub fn enable_url(&self) -> String {
        paths::enable(self.key())
    }
    pub fn disable_url(&self) -> String {
        paths::disable(self.key())
    }
    pub fn archive_url(&self) -> String {
        paths::archive(self.key())
    }
}

struct EventRow {
    event: DomainEvent,
    pub created_at: String,
}

impl EventRow {
    pub fn new(event: DomainEvent) -> Self {
        Self {
            created_at: format_utc(event.occurred_at),
            event,
        }
    }

    pub fn actor(&self) -> &str {
        &self.event.actor
    }

    pub fn action(&self) -> &str {
        match self.event.payload {
            EventPayload::FlagCreated { .. } => "created",
            EventPayload::FlagEnabled => "enabled",
            EventPayload::FlagDisabled => "disabled",
            EventPayload::FlagArchived => "archived",
            EventPayload::FlagRulesUpdated { .. } => "rules set",
        }
    }
}

fn layout(title: &str, css: &str, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="uk" style="scrollbar-gutter: stable;" {
            head {
                meta charset="UTF-8";
                meta name="viewport" content="width=device-width, initial-scale=1.0";
                title { "FlagEngine - " (title) }
                link rel="icon" href="data:,";
                style { (PreEscaped(STYLES)) (PreEscaped(css)) }
            }
            body { (body) }
        }
    }
}

fn status_badge(row: &FlagRow) -> Markup {
    html! {
        span class={ "dot " (row.status_modifier()) } {}
        (row.status_label())
    }
}

fn flag_subheader(row: &FlagRow) -> Markup {
    html! {
        div.sub-header {
            span.flag-key-heading { (row.key()) }
            span { (status_badge(row)) }
            span.time.u-end { "Updated " (row.updated_at) " UTC" }
        }
    }
}

fn flags_view(rows: &[FlagRow]) -> Markup {
    layout(
        "Flags",
        FLAGS_CSS,
        html! {
            div.header {
                h1 { "Flags" }
                a.btn-primary href=(paths::NEW) { "+ New Flag" }
            }

            div.sub-header {
                button.tab.active data-tab="" data-status="0" { "Active" }
                button.tab data-tab="" data-status="1" { "Archived" }
                button.tab data-tab="" data-status="2" { "All" }
                span.divider {}
                input #q.search type="search" placeholder="Search by key..."
                    autocomplete="off" spellcheck="false";
            }

            table {
                thead {
                    tr {
                        th { "Key" }
                        th.col-flag-status { "Status" }
                        th.col-time { "Updated (UTC)" }
                        th.col-flag-actions { "Action" }
                    }
                }
                tbody {
                    @for row in rows {
                        tr data-key=(row.key()) data-status=(row.filter()) hidden[row.is_archived()] {
                            td.cell-flag-key {
                                a class={ "flag-key-link " (row.status_modifier()) }
                                    href={ (row.url()) } { (row.key()) }
                            }
                            td { (status_badge(row)) }
                            td.time { (row.updated_at) }
                            td.cell-flag-actions {
                                @if row.can_enable() {
                                    form.flag-action-form method="POST"
                                        action={ (row.enable_url()) } {
                                        button.btn-inline { "turn on" }
                                    }
                                }
                                @if row.can_disable() {
                                    form.flag-action-form method="POST"
                                        action={ (&row.disable_url()) } {
                                        button.btn-inline { "turn off" }
                                    }
                                }
                                @if row.can_archive() {
                                    form.flag-action-form method="POST"
                                        action={ (&row.archive_url()) }
                                        onsubmit=( format!("return confirm('{ARCHIVE_CONFIRMATION_MSG}')") ) {
                                        button.btn-inline { "archive" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div.empty #empty hidden { "No flags found." }

            script { (PreEscaped(FLAGS_JS)) }
        },
    )
}

fn events_table(events: &[EventRow]) -> Markup {
    html! {
        table {
            thead {
                tr {
                    th.col-time { "Time (UTC)" }
                    th.col-actor { "Actor" }
                    th { "Action" }
                }
            }
            tbody {
                @for event in events {
                    tr {
                        td.time { (event.created_at) }
                        td.actor { (event.actor()) }
                        td { (event.action()) }
                    }
                }
            }
        }
    }
}

fn flag_view(row: &FlagRow, events: &[EventRow], has_more: bool) -> Markup {
    let key = row.key();
    layout(
        key,
        "",
        html! {
            div.header {
                h1 { "Flag" }
                a.btn-secondary href="/admin" { "← Flags" }
            }

            (flag_subheader(row))

            @if !row.is_archived() {
                div.actions {
                    @if row.can_disable() {
                        form method="POST" action={ "/admin/flags/" (key) "/disable?next=flag" } {
                            button.btn-primary { "Turn off" }
                        }
                    }
                    @if row.can_enable() {
                        form method="POST" action={ "/admin/flags/" (key) "/enable?next=flag" } {
                            button.btn-primary { "Turn on" }
                        }
                    }
                    @if row.can_archive() {
                        form method="POST" action={ "/admin/flags/" (key) "/archive?next=flag" }
                        onsubmit=( format!("return confirm('{ARCHIVE_CONFIRMATION_MSG}')") ) {
                            button.btn-secondary { "Archive" }
                        }
                    }
                }
            }

            h2.section { "History" }
            @if events.is_empty() {
                div.empty { "No events yet." }
            } @else {
                (events_table(events))
                @if has_more {
                    a.more href={ (paths::audit(key)) } { "All history →" }
                }
            }
        },
    )
}

async fn flags_page(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let service = state.service.clone();
    let flags = tokio::task::spawn_blocking(move || service.find_flags(FlagFilter::All)).await??;

    let rows: Vec<FlagRow> = flags.into_iter().map(FlagRow::new).collect();
    Ok(Html(flags_view(&rows).into_string()))
}

async fn flag_page(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Html<String>, AppError> {
    let service = state.service.clone();

    let (flag, audit) = tokio::task::spawn_blocking(move || {
        let flag = service
            .find_flag(&key)?
            .ok_or_else(|| FlagNotFound(key.clone()))?;

        let audit = service.find_audit(&key, None, 5)?;

        Ok::<_, AppError>((flag, audit))
    })
    .await??;

    let flag_row = FlagRow::new(flag);
    let event_rows: Vec<EventRow> = audit.events.into_iter().map(EventRow::new).collect();
    let has_more = audit.next_before.is_some();

    Ok(Html(
        flag_view(&flag_row, &event_rows, has_more).into_string(),
    ))
}

#[derive(Deserialize)]
struct CreateForm {
    key: String,
}

async fn create_flag(
    State(state): State<AppState>,
    Form(form): Form<CreateForm>,
) -> Result<Redirect, AppError> {
    let service = state.service.clone();

    tokio::task::spawn_blocking(move || service.create_flag(form.key, "admin".to_owned()))
        .await??;

    Ok(Redirect::to("/admin"))
}

async fn new_flag_page() -> Result<Html<String>, AppError> {
    Ok(Html(new_flag_view().into_string()))
}

fn new_flag_view() -> Markup {
    layout(
        "New flag",
        NEW_CSS,
        html! {
            div.header {
                h1 { "New flag" }
                a.btn-secondary href="/admin" { "← Flags" }
            }

            form.form-card method="POST"
                action="/admin/flags" {
                    label for="key" { "Key" }
                    input #key name="key" type="text" autofocus
                        autocomplete="off" spellcheck="false";
                    p.hint {
                        r#"1-64 characters: a-z, 0-9, ".", "_" and "-"."#
                        br;
                        "Must start and end with a letter or digit."
                        br;
                        "The key cannot be changed later and cannot be reused after archiving."
                    }
                    div.actions {
                        button.btn-primary type="submit" { "Create" }
                        a.btn-secondary href="/admin" { "Cancel" }
                    }
                }
        },
    )
}

#[derive(Deserialize)]
struct Next {
    next: Option<String>,
}

impl Next {
    fn target(&self, key: &str) -> String {
        match self.next.as_deref() {
            Some("flag") => format!("/admin/flags/{key}"),
            _ => "/admin".to_owned(),
        }
    }
}

async fn enable_flag(
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(next): Query<Next>,
) -> Result<Redirect, AppError> {
    let service = state.service.clone();
    let back = next.target(&key);
    tokio::task::spawn_blocking(move || service.enable_flag(key, "admin".to_owned())).await??;
    Ok(Redirect::to(&back))
}

async fn disable_flag(
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(next): Query<Next>,
) -> Result<Redirect, AppError> {
    let service = state.service.clone();
    let back = next.target(&key);
    tokio::task::spawn_blocking(move || service.disable_flag(key, "admin".to_owned())).await??;
    Ok(Redirect::to(&back))
}

async fn archive_flag(
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(next): Query<Next>,
) -> Result<Redirect, AppError> {
    let service = state.service.clone();
    let back = next.target(&key);
    tokio::task::spawn_blocking(move || service.archive_flag(key, "admin".to_owned())).await??;
    Ok(Redirect::to(&back))
}

#[derive(Deserialize)]
struct AuditQuery {
    before: Option<i64>,
}

async fn audit_flag_page(
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(query): Query<AuditQuery>,
) -> Result<Html<String>, AppError> {
    let service = state.service.clone();

    let (flag, audit) = tokio::task::spawn_blocking(move || {
        let flag = service
            .find_flag(&key)?
            .ok_or_else(|| FlagNotFound(key.clone()))?;

        let audit = service.find_audit(&key, query.before, 20)?;

        Ok::<_, AppError>((flag, audit))
    })
    .await??;

    let flag_row = FlagRow::new(flag);
    let event_rows: Vec<EventRow> = audit.events.into_iter().map(EventRow::new).collect();
    let next_before = audit.next_before;

    Ok(Html(
        audit_view(&flag_row, &event_rows, next_before).into_string(),
    ))
}

fn audit_view(row: &FlagRow, events: &[EventRow], next_before: Option<i64>) -> Markup {
    let key = row.key();

    layout(
        key,
        "",
        html! {
            div.header {
                h1 { "History" }
                a.btn-secondary href={"/admin/flags/" (key)} { "← Flag" }
            }

            (flag_subheader(row))

            @if events.is_empty() {
                div.empty { "No events yet." }
            } @else {
                (events_table(events))
                @if let Some(before) = next_before {
                    a.more href={ "/admin/flags/" (key) "/audit?before=" (&before) } { "Older →" }
                }
            }
        },
    )
}

// // Сторінка створення прапорця:
// nav.breadcrumbs {
//     a href="/admin" { "Flags" }
//     span.sep { "/" }
// }
// div.header {
//     h1 { "New flag" }
// }

// // Сторінка прапорця:
// nav.breadcrumbs {
//     a href="/admin" { "Flags" }
//     span.sep { "/" }
// }
// div.header {
//     h1 { "Flag" }
// }
// div.subheader {
//     span.flag-key title=(key) { (key) }
//     span.status { (status_label) }
//     span.updated { (updated_label) }
// }

// // Сторінка історії:
// nav.breadcrumbs {
//     a href="/admin" { "Flags" }
//     span.sep { "/" }
//     a href=(paths::flag(key)) { "Flag" }
//     span.sep { "/" }
// }
// div.header {
//     h1 { "History" }
// }
