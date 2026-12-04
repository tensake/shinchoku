use std::{collections::BTreeSet, sync::LazyLock};

use axum::{
    http::{HeaderValue, header::CONTENT_SECURITY_POLICY},
    response::{Html, IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use leptos::prelude::use_context;
use regex::{Captures, Regex};
use sha2::{Digest, Sha256};

use crate::CONTENT_SECURITY_POLICY_VALUE;

pub struct Page(pub String);

#[derive(Clone, Copy)]
pub struct Fragment;

// Consume quoted attributes as units so data and text containing 'style="' remain intact.
// Only the layout properties emitted by the pinned Aikyatchi components are recognized.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<[A-Za-z][A-Za-z0-9-]*(?:[^<>"']|"[^"]*"|'[^']*')*>"#)
        .expect("valid start tag pattern")
});
static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#" style="((?:(?:--ak-[a-z-]+|left|top|inset-block-start|max-block-size): *(?:-?[0-9]+(?:\.[0-9]+)?(?:%|px|rem|ms|deg)?|var\(--ak-[a-z-]+\));)+)"|"[^"]*"|'[^']*'"#)
        .expect("valid style attribute pattern")
});

impl IntoResponse for Page {
    fn into_response(self) -> Response {
        if use_context::<Fragment>().is_some() {
            return fragment(self.0).into_response();
        }
        let mut hashes = BTreeSet::new();
        let html = self.0;
        for tag in TAG.find_iter(&html) {
            for capture in ATTRIBUTE.captures_iter(tag.as_str()) {
                if let Some(style) = capture.get(1) {
                    hashes.insert(STANDARD.encode(Sha256::digest(style.as_str())));
                }
            }
        }
        let mut response = Html(html).into_response();
        if !hashes.is_empty() {
            let mut policy =
                format!("{CONTENT_SECURITY_POLICY_VALUE}; style-src-attr 'unsafe-hashes'");
            for hash in hashes {
                policy.push_str(&format!(" 'sha256-{hash}'"));
            }
            response.headers_mut().insert(
                CONTENT_SECURITY_POLICY,
                HeaderValue::from_str(&policy).expect("CSP uses fixed text and base64 hashes"),
            );
        }
        response
    }
}

pub fn fragment(html: String) -> Html<String> {
    Html(
        TAG.replace_all(&html, |tag: &Captures<'_>| {
            ATTRIBUTE
                .replace_all(&tag[0], |attribute: &Captures<'_>| {
                    attribute.get(1).map_or_else(
                        || attribute[0].to_owned(),
                        |style| format!(r#" data-component-style="{}""#, style.as_str()),
                    )
                })
                .into_owned()
        })
        .into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use leptos::prelude::Owner;

    use super::*;

    #[test]
    fn a_page_only_authorizes_recognized_layout_declarations() {
        let html = r#"<div style="--ak-chart-height:224px;left:40%;--ak-carousel-item:10rem;--ak-column-label-width:10%;--ak-column-label-height:20%;"></div>
            <p style="background:url(other);">Text</p>"#;
        let response = Owner::new().with(|| Page(html.into()).into_response());
        let policy = response.headers()[CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        let hash = STANDARD.encode(Sha256::digest(
            "--ak-chart-height:224px;left:40%;--ak-carousel-item:10rem;--ak-column-label-width:10%;--ak-column-label-height:20%;",
        ));
        assert_eq!(
            policy,
            format!(
                "{CONTENT_SECURITY_POLICY_VALUE}; style-src-attr 'unsafe-hashes' 'sha256-{hash}'"
            )
        );
    }

    #[test]
    fn fragments_keep_layout_data_separate_from_text_and_attributes() {
        let html =
            r#"<span data-example=' style="left:30%;"' style="left:40%;">style="left:50%;"</span>"#;
        assert_eq!(
            fragment(html.into()).0,
            r#"<span data-example=' style="left:30%;"' data-component-style="left:40%;">style="left:50%;"</span>"#
        );
    }
}
