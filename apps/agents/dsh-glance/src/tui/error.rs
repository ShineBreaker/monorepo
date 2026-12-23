//! TUI 错误分类、本地化渲染与敏感信息脱敏。

use crate::auth;
use crate::ds_bot::{DsBotApiError, DsBotBindingError};
use crate::i18n::{self, Locale, LocalizedMessage};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigProblem {
    NoDir,
    Unreadable,
    Invalid,
}

/// 已知 secret 与 token 形状的擦除器；不实现 Debug 暴露内部值。
#[derive(Clone)]
pub struct SecretRedactor {
    secret: Option<String>,
}

impl fmt::Debug for SecretRedactor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretRedactor(***)")
    }
}

impl SecretRedactor {
    pub fn new(secret: Option<String>) -> Self {
        Self {
            secret: secret.filter(|value| !value.is_empty()),
        }
    }

    pub fn none() -> Self {
        Self { secret: None }
    }

    /// auth::redact_text → 精确擦除已知 secret → 擦除 token 形状与配置赋值形状 →
    /// 控制字符清理与展示截断。幂等。
    pub fn redact(&self, text: &str) -> String {
        let mut output = auth::redact_text(text);
        if let Some(secret) = &self.secret {
            output = output.replace(secret.as_str(), "***");
        }
        output = erase_token_shapes(&output);
        output = erase_token_assignments(&output);
        truncate_detail(clean_inline(&output))
    }
}

fn erase_token_shapes(input: &str) -> String {
    const LIVE_PREFIX: &str = "dsb_live_";
    const GENERIC_PREFIX: &str = "dsb_";
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        let live = rest.find(LIVE_PREFIX);
        let generic = rest.find(GENERIC_PREFIX);
        let found = match (live, generic) {
            (Some(live_at), Some(generic_at)) if generic_at < live_at => {
                Some((generic_at, GENERIC_PREFIX.len()))
            }
            (Some(live_at), _) => Some((live_at, LIVE_PREFIX.len())),
            (None, Some(generic_at)) => Some((generic_at, GENERIC_PREFIX.len())),
            (None, None) => None,
        };
        let Some((start, prefix_len)) = found else {
            output.push_str(rest);
            break;
        };
        output.push_str(&rest[..start]);
        let after = start + prefix_len;
        let mut end = after;
        for (offset, character) in rest[after..].char_indices() {
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-') {
                end = after + offset + character.len_utf8();
            } else {
                break;
            }
        }
        if end > after {
            output.push_str("***");
            rest = &rest[end..];
        } else {
            output.push_str(&rest[start..after]);
            rest = &rest[after..];
        }
    }
    output
}

fn erase_token_assignments(input: &str) -> String {
    const KEY: &str = "ds_bot_token";
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(position) = rest.find(KEY) {
        output.push_str(&rest[..position]);
        output.push_str(KEY);
        let tail = &rest[position + KEY.len()..];
        let trimmed = tail.trim_start();
        let whitespace_len = tail.len() - trimmed.len();
        let Some(separator) = trimmed.chars().next().filter(|ch| *ch == '=' || *ch == ':') else {
            rest = tail;
            continue;
        };
        output.push_str(&tail[..whitespace_len]);
        output.push(separator);
        let after_separator = &trimmed[separator.len_utf8()..];
        let trimmed_value = after_separator.trim_start();
        let value_ws = after_separator.len() - trimmed_value.len();
        output.push_str(&after_separator[..value_ws]);
        let Some(quote) = trimmed_value
            .chars()
            .next()
            .filter(|ch| *ch == '"' || *ch == '\'')
        else {
            let end = trimmed_value
                .find(|ch: char| ch.is_whitespace() || matches!(ch, ';' | ',' | '}'))
                .unwrap_or(trimmed_value.len());
            output.push_str("***");
            rest = &trimmed_value[end..];
            continue;
        };
        output.push(quote);
        output.push_str("***");
        output.push(quote);
        let body = &trimmed_value[quote.len_utf8()..];
        let mut consumed = body.len();
        let mut escaped = false;
        for (offset, character) in body.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if character == '\\' {
                escaped = true;
                continue;
            }
            if character == quote {
                consumed = offset + character.len_utf8();
                break;
            }
        }
        rest = &body[consumed..];
    }
    output.push_str(rest);
    output
}

fn clean_inline(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_control()
            || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            output.push(' ');
        } else {
            output.push(character);
        }
    }
    output.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_detail(text: String) -> String {
    const MAX_CHARS: usize = 500;
    const MAX_BYTES: usize = 2048;
    if text.chars().count() <= MAX_CHARS && text.len() <= MAX_BYTES {
        return text;
    }
    let mut output = String::new();
    for character in text.chars().take(MAX_CHARS) {
        if output.len() + character.len_utf8() > MAX_BYTES {
            break;
        }
        output.push(character);
    }
    output
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiError {
    Config(ConfigProblem),
    Binding(DsBotBindingError),
    Api {
        status: Option<u16>,
        code: Option<String>,
        message: Option<String>,
    },
    Network(String),
    Protocol(String),
    Localized(LocalizedMessage),
}

impl UiError {
    /// 构造即脱敏；Debug 与渲染都不会带出 token。
    pub fn from_api(error: DsBotApiError, redactor: &SecretRedactor) -> Self {
        match error {
            DsBotApiError::Config(binding) => Self::Binding(binding),
            DsBotApiError::Network(message) => Self::Network(redactor.redact(&message)),
            DsBotApiError::Protocol(message) => Self::Protocol(redactor.redact(&message)),
            DsBotApiError::Http {
                status,
                code,
                message,
            } => Self::Api {
                status: Some(status),
                code,
                message: message.map(|message| redactor.redact(&message)),
            },
        }
    }

    pub fn render_title(&self, locale: Locale) -> String {
        match self {
            Self::Config(ConfigProblem::NoDir) => i18n::t_in(locale, "tui.error.config_no_dir"),
            Self::Config(ConfigProblem::Unreadable) => {
                i18n::t_in(locale, "tui.error.config_unreadable")
            }
            Self::Config(ConfigProblem::Invalid) => i18n::t_in(locale, "tui.error.config_invalid"),
            Self::Binding(DsBotBindingError::EndpointMissing) => {
                i18n::t_in(locale, "tui.error.endpoint_missing")
            }
            Self::Binding(DsBotBindingError::EndpointInvalid) => {
                i18n::t_in(locale, "tui.error.endpoint_invalid")
            }
            Self::Binding(DsBotBindingError::TokenMissing) => {
                i18n::t_in(locale, "tui.error.token_missing")
            }
            Self::Localized(message) => message.render(locale),
            Self::Network(_) => i18n::t_in(locale, "tui.error.network"),
            Self::Protocol(_) => i18n::t_in(locale, "tui.error.protocol"),
            Self::Api { status, code, .. } => {
                let code = code.as_deref();
                if *status == Some(401) {
                    i18n::t_in(locale, "tui.error.unauthorized")
                } else if *status == Some(403) {
                    match code {
                        Some("api/token-paused") => i18n::t_in(locale, "tui.error.token_paused"),
                        Some("api/scope-required") => {
                            i18n::t_in(locale, "tui.error.scope_required")
                        }
                        Some("api/target-forbidden") => {
                            i18n::t_in(locale, "tui.error.target_forbidden")
                        }
                        Some("api/action-not-permitted") => {
                            i18n::t_in(locale, "tui.error.action_not_permitted")
                        }
                        _ => i18n::t_in(locale, "tui.error.forbidden"),
                    }
                } else if *status == Some(404) {
                    i18n::t_in(locale, "tui.error.not_found")
                } else if *status == Some(409) {
                    i18n::t_in(locale, "tui.error.stale_action")
                } else if *status == Some(400) {
                    i18n::t_in(locale, "tui.error.invalid_request")
                } else if *status == Some(429) {
                    i18n::t_in(locale, "tui.error.rate_limited")
                } else if *status == Some(503) && code == Some("bot/read-only") {
                    i18n::t_in(locale, "tui.error.read_only")
                } else {
                    i18n::t_in(locale, "tui.error.server")
                }
            }
        }
    }

    pub fn render_detail(&self, _locale: Locale, redactor: &SecretRedactor) -> Option<String> {
        let detail = match self {
            Self::Api { message, .. } => message.as_deref()?,
            Self::Network(message) | Self::Protocol(message) => message.as_str(),
            Self::Config(_) | Self::Binding(_) | Self::Localized(_) => return None,
        };
        let cleaned = redactor.redact(detail);
        (!cleaned.is_empty()).then_some(cleaned)
    }

    pub fn render_guidance(&self, locale: Locale) -> Vec<String> {
        let line = match self {
            Self::Config(ConfigProblem::NoDir) => i18n::t_in(locale, "tui.error.guide.config_dir"),
            Self::Config(ConfigProblem::Unreadable) => {
                i18n::t_in(locale, "tui.error.guide.config_unreadable")
            }
            Self::Config(ConfigProblem::Invalid) => {
                i18n::t_in(locale, "tui.error.guide.config_invalid")
            }
            Self::Binding(DsBotBindingError::EndpointMissing) => {
                i18n::t_in(locale, "tui.error.guide.endpoint_missing")
            }
            Self::Binding(DsBotBindingError::EndpointInvalid) => {
                i18n::t_in(locale, "tui.error.guide.endpoint_invalid")
            }
            Self::Binding(DsBotBindingError::TokenMissing) => {
                i18n::t_in(locale, "tui.error.guide.token_missing")
            }
            Self::Network(_) => i18n::t_in(locale, "tui.error.guide.network"),
            Self::Protocol(_) => i18n::t_in(locale, "tui.error.guide.protocol"),
            Self::Localized(message) if message.key == "tui.error.stream_ended" => {
                i18n::t_in(locale, "tui.error.guide.stream_ended")
            }
            Self::Localized(_) => return Vec::new(),
            Self::Api { status, code, .. } => {
                if *status == Some(401) {
                    i18n::t_in(locale, "tui.error.guide.unauthorized")
                } else if *status == Some(403) {
                    match code.as_deref() {
                        Some("api/token-paused") => {
                            i18n::t_in(locale, "tui.error.guide.token_paused")
                        }
                        Some("api/scope-required") => {
                            i18n::t_in(locale, "tui.error.guide.scope_required")
                        }
                        Some("api/target-forbidden") => {
                            i18n::t_in(locale, "tui.error.guide.target_forbidden")
                        }
                        Some("api/action-not-permitted") => {
                            i18n::t_in(locale, "tui.error.guide.action_not_permitted")
                        }
                        _ => i18n::t_in(locale, "tui.error.guide.forbidden"),
                    }
                } else if *status == Some(404) {
                    i18n::t_in(locale, "tui.error.guide.not_found")
                } else if *status == Some(409) {
                    i18n::t_in(locale, "tui.error.guide.stale_action")
                } else if *status == Some(400) {
                    i18n::t_in(locale, "tui.error.guide.invalid_request")
                } else if *status == Some(429) {
                    i18n::t_in(locale, "tui.error.guide.rate_limited")
                } else if *status == Some(503) && code.as_deref() == Some("bot/read-only") {
                    i18n::t_in(locale, "tui.error.guide.read_only")
                } else {
                    i18n::t_in(locale, "tui.error.guide.server")
                }
            }
        };
        vec![line]
    }
}

#[cfg(test)]
mod tests {
    use super::{
        erase_token_assignments, erase_token_shapes, ConfigProblem, SecretRedactor, UiError,
    };
    use crate::ds_bot::{DsBotApiError, DsBotBindingError};
    use crate::i18n::Locale;

    #[test]
    fn config_errors_map_without_detail() {
        let redactor = SecretRedactor::none();
        for (problem, zh, en) in [
            (
                ConfigProblem::NoDir,
                "tui.error.config_no_dir",
                "tui.error.config_no_dir",
            ),
            (
                ConfigProblem::Unreadable,
                "tui.error.config_unreadable",
                "tui.error.config_unreadable",
            ),
            (
                ConfigProblem::Invalid,
                "tui.error.config_invalid",
                "tui.error.config_invalid",
            ),
        ] {
            let error = UiError::Config(problem);
            assert_eq!(
                error.render_title(Locale::ZhCn),
                crate::i18n::t_in(Locale::ZhCn, zh)
            );
            assert_eq!(
                error.render_title(Locale::En),
                crate::i18n::t_in(Locale::En, en)
            );
            assert_eq!(error.render_detail(Locale::ZhCn, &redactor), None);
            assert_eq!(error.render_detail(Locale::En, &redactor), None);
            assert!(!error.render_guidance(Locale::ZhCn).is_empty());
            assert!(!error.render_guidance(Locale::En).is_empty());
        }
    }

    #[test]
    fn binding_errors_map_to_localized_titles_and_guidance() {
        for (binding, key) in [
            (
                DsBotBindingError::EndpointMissing,
                "tui.error.endpoint_missing",
            ),
            (
                DsBotBindingError::EndpointInvalid,
                "tui.error.endpoint_invalid",
            ),
            (DsBotBindingError::TokenMissing, "tui.error.token_missing"),
        ] {
            let error = UiError::Binding(binding);
            assert_eq!(
                error.render_title(Locale::En),
                crate::i18n::t_in(Locale::En, key)
            );
            assert_eq!(
                error.render_detail(Locale::En, &SecretRedactor::none()),
                None
            );
            assert!(!error.render_guidance(Locale::En).is_empty());
        }
    }

    #[test]
    fn api_error_matrix_maps_statuses_and_codes() {
        let redactor = SecretRedactor::none();
        let cases: Vec<(u16, Option<&str>, &str)> = vec![
            (401, None, "tui.error.unauthorized"),
            (403, Some("api/token-paused"), "tui.error.token_paused"),
            (403, Some("api/scope-required"), "tui.error.scope_required"),
            (
                403,
                Some("api/target-forbidden"),
                "tui.error.target_forbidden",
            ),
            (
                403,
                Some("api/action-not-permitted"),
                "tui.error.action_not_permitted",
            ),
            (403, Some("api/other"), "tui.error.forbidden"),
            (404, Some("bot/not-found"), "tui.error.not_found"),
            (409, Some("run/stale-action"), "tui.error.stale_action"),
            (400, Some("api/invalid"), "tui.error.invalid_request"),
            (429, None, "tui.error.rate_limited"),
            (503, Some("bot/read-only"), "tui.error.read_only"),
            (500, None, "tui.error.server"),
            (502, Some("other"), "tui.error.server"),
        ];
        for (status, code, key) in cases {
            let error = UiError::from_api(
                DsBotApiError::Http {
                    status,
                    code: code.map(str::to_owned),
                    message: Some("server said something".to_owned()),
                },
                &redactor,
            );
            assert_eq!(
                error.render_title(Locale::ZhCn),
                crate::i18n::t_in(Locale::ZhCn, key),
                "{status} {code:?}"
            );
            assert_eq!(
                error.render_detail(Locale::ZhCn, &redactor).as_deref(),
                Some("server said something")
            );
            assert!(!error.render_guidance(Locale::ZhCn).is_empty());
        }
        let network = UiError::from_api(
            DsBotApiError::Network("connection refused".to_owned()),
            &redactor,
        );
        assert_eq!(
            network.render_title(Locale::En),
            crate::i18n::t_in(Locale::En, "tui.error.network")
        );
        let protocol = UiError::from_api(
            DsBotApiError::Protocol("broken frame".to_owned()),
            &redactor,
        );
        assert_eq!(
            protocol.render_title(Locale::En),
            crate::i18n::t_in(Locale::En, "tui.error.protocol")
        );
        let binding = UiError::from_api(
            DsBotApiError::Config(DsBotBindingError::EndpointInvalid),
            &redactor,
        );
        assert!(matches!(
            binding,
            UiError::Binding(DsBotBindingError::EndpointInvalid)
        ));
    }

    #[test]
    fn secret_redactor_erases_known_token_shapes_and_control_characters() {
        let secret = "unit-secret-value";
        let redactor = SecretRedactor::new(Some(secret.to_owned()));
        let raw = format!(
            "Bearer {secret} dsb_live_abc123 dsb_plain-token token=inline \u{1b}[31m\nds_bot_token = \"other-secret\" \u{202e}evil"
        );
        let redacted = redactor.redact(&raw);
        assert!(!redacted.contains(secret));
        assert!(!redacted.contains("dsb_live_"));
        assert!(!redacted.contains("dsb_"));
        assert!(!redacted.contains("other-secret"));
        assert!(!redacted.contains("inline"));
        assert!(!redacted.contains('\u{1b}'));
        assert!(!redacted.contains('\u{202e}'));
        assert!(!redacted.contains('\n'));
        let again = redactor.redact(&redacted);
        assert_eq!(redacted, again);
        assert!(format!("{redactor:?}").contains("***"));
        assert!(!format!("{redactor:?}").contains(secret));
        assert!(erase_token_shapes("pre dsb_live_x post").contains("***"));
        assert_eq!(
            erase_token_assignments("ds_bot_token: 'x' tail"),
            "ds_bot_token: '***' tail"
        );
    }

    #[test]
    fn redactor_truncates_long_detail_and_keeps_utf8_boundaries() {
        let redactor = SecretRedactor::none();
        let raw = "秘密".repeat(400);
        let redacted = redactor.redact(&raw);
        assert!(redacted.chars().count() <= 500);
        assert!(redacted.len() <= 2048);
        assert!(std::str::from_utf8(redacted.as_bytes()).is_ok());
    }
}
