//! Auditable error reports for ordinary (non-crash) failures.
//!
//! Every error banner or popup in the app offers the same two
//! actions: copy a complete error report, or open a prefilled
//! GitHub issue carrying that same report. This module is the
//! one place that report is composed, so the format cannot
//! drift between surfaces.
//!
//! **What a report contains:** the error message as shown, the
//! underlying source detail when the caller has one, where it
//! happened (a surface or action name), the app version, a
//! short session summary, and a timestamp.
//! **What it never contains:** phone numbers, JIDs, message
//! contents, or contact names. The session summary is built
//! only from fixed-vocabulary state (mode, connected or not,
//! sync state), and every free-text field is passed through
//! [`crate::crash::scrub_for_display`] at capture, which masks
//! secret shapes, phone-like digit runs, and the home path.

use crate::crash::{percent_encode, scrub_for_display, GITHUB_REPO};

/// A short, fixed-vocabulary summary of the session state at
/// the moment an error was reported. Callers fill it from
/// coarse state only; it has no field that could hold a phone
/// number, a JID, a name, or message content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    /// `"live"` or `"demo"`.
    pub mode: String,
    /// Whether a live session is currently connected.
    pub connected: bool,
    /// One of `"syncing"`, `"synced"`, `"not synced"`, or
    /// `"not applicable"` (demo mode).
    pub sync_state: String,
}

impl SessionSummary {
    /// Builds a summary from coarse session state.
    #[must_use]
    pub fn new(mode: &str, connected: bool, sync_state: &str) -> Self {
        Self { mode: mode.to_owned(), connected, sync_state: sync_state.to_owned() }
    }

    /// The demo-mode summary: never connected, sync not applicable.
    #[must_use]
    pub fn demo() -> Self {
        Self::new("demo", false, "not applicable")
    }
}

/// One auditable error report, composed once and shared by the
/// copy-to-clipboard text and the prefilled GitHub issue body:
/// the two are the same text by construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorReport {
    /// The error message as shown to the user (scrubbed).
    pub message: String,
    /// The underlying or source error detail, when available
    /// (scrubbed).
    pub source: Option<String>,
    /// Where it happened: a surface or action name such as
    /// `"notice banner"` or `"connect: start live session"`.
    pub context: String,
    /// The app version that produced the error.
    pub app_version: String,
    /// The fixed-vocabulary session summary.
    pub session: SessionSummary,
    /// Unix timestamp (seconds) of the capture.
    pub timestamp_unix: i64,
}

impl ErrorReport {
    /// Captures a report, scrubbing every free-text field so a
    /// message that happens to interpolate an identifier or a
    /// secret shape never reaches the clipboard or GitHub.
    #[must_use]
    pub fn capture(
        message: &str,
        source: Option<&str>,
        context: &str,
        app_version: &str,
        session: SessionSummary,
    ) -> Self {
        Self {
            message: scrub_for_display(&scrub_jids(message)),
            source: source.map(|s| scrub_for_display(&scrub_jids(s))),
            context: scrub_for_display(&scrub_jids(context)),
            app_version: app_version.to_owned(),
            session,
            timestamp_unix: unix_now(),
        }
    }

    /// The exact report text. This is what Copy puts on the
    /// clipboard and what the issue body carries, verbatim.
    #[must_use]
    pub fn to_text(&self) -> String {
        format!(
            "ZapRust error report\n\
             Error: {message}\n\
             Details: {source}\n\
             Where: {context}\n\
             App version: {version}\n\
             OS: {os} ({arch})\n\
             Session: mode={mode}, connected={connected}, sync={sync}\n\
             Time (unix): {ts}\n\
             \n\
             Privacy note: this report was generated locally. It contains no phone \
             numbers, chat identifiers, message contents, or contact names. Please \
             check it once more before submitting.",
            message = self.message,
            source = self.source.as_deref().unwrap_or("none"),
            context = self.context,
            version = self.app_version,
            os = std::env::consts::OS,
            arch = std::env::consts::ARCH,
            mode = self.session.mode,
            connected = if self.session.connected { "yes" } else { "no" },
            sync = self.session.sync_state,
            ts = self.timestamp_unix,
        )
    }

    /// The issue title: the error message, shortened so a long
    /// message cannot produce an unwieldy URL or title.
    #[must_use]
    pub fn issue_title(&self) -> String {
        const MAX: usize = 120;
        if self.message.chars().count() <= MAX {
            format!("Error: {}", self.message)
        } else {
            let head: String = self.message.chars().take(MAX).collect();
            format!("Error: {head}...")
        }
    }

    /// The prefilled GitHub new-issue URL for this report.
    /// Opening it sends nothing: the user reviews the prefilled
    /// issue and presses submit themselves.
    ///
    /// Browser and server URL limits (GitHub rejects overly
    /// long URLs) cap how much report text the URL can carry.
    /// A report that would exceed the cap is truncated in the
    /// URL only, with a note saying so; the full text always
    /// remains available through "Copy error details".
    #[must_use]
    pub fn issue_url(&self) -> String {
        /// Kept below the roughly 8K URL ceiling GitHub
        /// enforces, with headroom for the title parameter.
        const MAX_URL_CHARS: usize = 7_500;
        const TRUNCATED_NOTE: &str = "\n\n[Truncated: the full report is longer than a browser URL can carry. Use \"Copy error details\" in the app and paste the full text here.]";
        let build = |body: &str| {
            format!(
                "https://github.com/{GITHUB_REPO}/issues/new?title={}&body={}",
                percent_encode(&self.issue_title()),
                percent_encode(body),
            )
        };
        let full = self.to_text();
        let url = build(&full);
        if url.len() <= MAX_URL_CHARS {
            return url;
        }
        let mut body = full;
        loop {
            let candidate = format!("{body}{TRUNCATED_NOTE}");
            let url = build(&candidate);
            if url.len() <= MAX_URL_CHARS || body.is_empty() {
                return url;
            }
            let half = body
                .char_indices()
                .nth(body.chars().count() / 2)
                .map_or(0, |(i, _)| i);
            body.truncate(half);
        }
    }
}

/// Removes WhatsApp JID shapes (`<number>@s.whatsapp.net`,
/// `<id>@g.us`, `<id>@lid`, `status@broadcast`) whole. The
/// shared display scrubber masks long digit runs but leaves
/// the domain suffix behind, and a report must not carry a
/// chat identifier in any form, so the entire JID, local part
/// and domain, is replaced with `***` before that scrub runs.
fn scrub_jids(text: &str) -> String {
    const DOMAINS: &[&str] = &["s.whatsapp.net", "g.us", "lid", "broadcast"];
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let rest = &text[i + 1..];
            if let Some(domain) = DOMAINS.iter().find(|d| rest.starts_with(**d)) {
                // Drop the local part already emitted: JID
                // local parts are digits and separators, or a
                // short word for the broadcast address.
                while out.ends_with(|c: char| {
                    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '+')
                }) {
                    out.pop();
                }
                out.push_str("***");
                i += 1 + domain.len();
                continue;
            }
        }
        let ch_len = text[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&text[i..i + ch_len]);
        i += ch_len;
    }
    out
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ErrorReport {
        ErrorReport::capture(
            "Could not save the pasted image: disk full",
            Some("os error 28: No space left on device"),
            "notice banner",
            "1.0.1",
            SessionSummary::new("live", true, "synced"),
        )
    }

    /// Decodes one percent-encoded query component (`%XX` and
    /// nothing else; the encoder never emits `+` for a space).
    fn percent_decode(s: &str) -> String {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap();
                out.push(u8::from_str_radix(hex, 16).unwrap());
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    fn query_param<'a>(url: &'a str, name: &str) -> &'a str {
        let query = url.split_once('?').unwrap().1;
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == name {
                    return v;
                }
            }
        }
        panic!("no {name} param in {url}");
    }

    #[test]
    fn copy_text_contains_every_required_field() {
        let text = sample().to_text();
        assert!(text.contains("Error: Could not save the pasted image: disk full"), "{text}");
        assert!(text.contains("Details: os error 28: No space left on device"), "{text}");
        assert!(text.contains("Where: notice banner"), "{text}");
        assert!(text.contains("App version: 1.0.1"), "{text}");
        assert!(text.contains("Session: mode=live, connected=yes, sync=synced"), "{text}");
        assert!(text.contains("Time (unix):"), "{text}");
    }

    #[test]
    fn copy_text_without_a_source_says_none() {
        let report = ErrorReport::capture(
            "Export failed",
            None,
            "chat export",
            "1.0.1",
            SessionSummary::demo(),
        );
        let text = report.to_text();
        assert!(text.contains("Details: none"), "{text}");
        assert!(text.contains("Session: mode=demo, connected=no, sync=not applicable"), "{text}");
    }

    #[test]
    fn copy_text_contains_no_personal_data() {
        // A message and source that (badly) interpolate a phone
        // number, a JID, and a secret must be scrubbed at
        // capture: none of them may reach the report text.
        let report = ErrorReport::capture(
            "Send to +62 812-3456-7890 (6281234567890@s.whatsapp.net) failed",
            Some("Authorization: Bearer abcDEF123456789"),
            "notice banner",
            "1.0.1",
            SessionSummary::new("live", false, "not synced"),
        );
        let text = report.to_text();
        assert!(!text.contains("812-3456"), "phone number leaked: {text}");
        assert!(!text.contains("6281234567890"), "JID digits leaked: {text}");
        assert!(!text.contains("@s.whatsapp.net"), "JID leaked: {text}");
        assert!(!text.contains("whatsapp"), "JID domain leaked: {text}");
        assert!(!text.contains("abcDEF123456789"), "secret leaked: {text}");
        // The session summary is fixed vocabulary only.
        assert!(text.contains("Session: mode=live, connected=no, sync=not synced"), "{text}");
    }

    #[test]
    fn issue_url_round_trips_to_the_intended_title_and_body() {
        let report = sample();
        let url = report.issue_url();
        assert!(url.starts_with("https://github.com/fanyzp/zaprust/issues/new?"), "{url}");
        assert!(!url.contains(' '), "no raw spaces in a URL: {url}");
        assert_eq!(percent_decode(query_param(&url, "title")), report.issue_title());
        assert_eq!(percent_decode(query_param(&url, "body")), report.to_text());
        assert_eq!(report.issue_title(), "Error: Could not save the pasted image: disk full");
    }

    #[test]
    fn issue_url_stays_within_browser_limits_for_a_huge_report() {
        let huge = "attachment refused for a very long file name ".repeat(1_000);
        let report = ErrorReport::capture(
            &huge,
            None,
            "composer: attach files",
            "1.0.0",
            SessionSummary::demo(),
            1_796_000_000,
        );
        assert!(report.to_text().len() > 40_000);
        let url = report.issue_url();
        assert!(url.len() <= 7_500, "url is {} chars", url.len());
        let body = percent_decode(query_param(&url, "body"));
        assert!(body.contains("[Truncated:"), "body must say it was truncated: {body}");
        assert!(body.starts_with("ZapRust error report"), "{body}");
    }
}
