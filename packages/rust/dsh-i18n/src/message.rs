//! 结构化本地化消息：key 加具名参数（文本或嵌套消息），渲染时按语言递归插值。

use std::fmt;
use std::marker::PhantomData;

use crate::catalog::CatalogSource;
use crate::locale::Locale;

/// 可在界面或 CLI 展示的结构化消息；`key` 必须是字典里的字面量。
pub struct LocalizedMessage<C: CatalogSource> {
    pub key: &'static str,
    pub args: Vec<(&'static str, Argument<C>)>,
    marker: PhantomData<fn() -> C>,
}

/// 具名参数的值：普通文本，或可递归渲染的另一条本地化消息。
pub enum Argument<C: CatalogSource> {
    Text(String),
    Message(Box<LocalizedMessage<C>>),
}

impl<C: CatalogSource> LocalizedMessage<C> {
    pub fn new(key: &'static str) -> Self {
        Self {
            key,
            args: Vec::new(),
            marker: PhantomData,
        }
    }

    pub fn text(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.args.push((name, Argument::Text(value.into())));
        self
    }

    pub fn message(mut self, name: &'static str, nested: LocalizedMessage<C>) -> Self {
        self.args.push((name, Argument::Message(Box::new(nested))));
        self
    }

    /// 按 `locale` 渲染模板并递归替换 `{name}` 占位符；缺参或命名非法时保留原样。
    pub fn render(&self, locale: Locale) -> String {
        let template = C::catalog().translate(locale, self.key);
        let rendered: Vec<(&str, String)> = self
            .args
            .iter()
            .map(|(name, argument)| (*name, argument.render(locale)))
            .collect();
        let args: Vec<(&str, &str)> = rendered
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        interpolate(&template, &args)
    }
}

impl<C: CatalogSource> Argument<C> {
    fn render(&self, locale: Locale) -> String {
        match self {
            Self::Text(value) => value.clone(),
            Self::Message(nested) => nested.render(locale),
        }
    }
}

impl<C: CatalogSource> Clone for LocalizedMessage<C> {
    fn clone(&self) -> Self {
        Self {
            key: self.key,
            args: self.args.clone(),
            marker: PhantomData,
        }
    }
}

impl<C: CatalogSource> Clone for Argument<C> {
    fn clone(&self) -> Self {
        match self {
            Self::Text(value) => Self::Text(value.clone()),
            Self::Message(nested) => Self::Message(nested.clone()),
        }
    }
}

impl<C: CatalogSource> fmt::Debug for LocalizedMessage<C> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LocalizedMessage")
            .field("key", &self.key)
            .field("args", &self.args)
            .finish()
    }
}

impl<C: CatalogSource> fmt::Debug for Argument<C> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(value) => formatter.debug_tuple("Text").field(value).finish(),
            Self::Message(nested) => formatter.debug_tuple("Message").field(nested).finish(),
        }
    }
}

impl<C: CatalogSource> PartialEq for LocalizedMessage<C> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.args == other.args
    }
}

impl<C: CatalogSource> Eq for LocalizedMessage<C> {}

impl<C: CatalogSource> PartialEq for Argument<C> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text(left), Self::Text(right)) => left == right,
            (Self::Message(left), Self::Message(right)) => left == right,
            _ => false,
        }
    }
}

impl<C: CatalogSource> Eq for Argument<C> {}

/// 用 `{[a-z0-9_]+}` 命名的占位符做单趟替换：缺参或命名非法时原样保留，已替换文本不再展开。
pub fn interpolate(template: &str, args: &[(&str, &str)]) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        output.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find('}') {
            let name = &after_open[..close];
            if is_placeholder_name(name) {
                match args.iter().find(|(key, _)| *key == name) {
                    Some((_, value)) => output.push_str(value),
                    None => {
                        output.push('{');
                        output.push_str(name);
                        output.push('}');
                    }
                }
                rest = &after_open[close + 1..];
                continue;
            }
        }
        output.push('{');
        rest = after_open;
    }
    output.push_str(rest);
    output
}

fn is_placeholder_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::{interpolate, LocalizedMessage};
    use crate::catalog::{Catalog, CatalogSource};
    use crate::locale::Locale;

    struct TestCatalog;

    impl CatalogSource for TestCatalog {
        fn catalog() -> &'static Catalog {
            static CATALOG: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
            CATALOG.get_or_init(|| {
                Catalog::from_groups(
                    &[(
                        "core",
                        r#"{"core.connect.rejected":"拒绝（{code}）：{message}","core.connect.protocol.http_status":"HTTP {status}：{body}","core.connect.diagnostic":"{error}"}"#,
                    )],
                    &[(
                        "core",
                        r#"{"core.connect.rejected":"Rejected ({code}): {message}","core.connect.protocol.http_status":"HTTP {status}: {body}","core.connect.diagnostic":"{error}"}"#,
                    )],
                )
            })
        }
    }

    type Message = LocalizedMessage<TestCatalog>;

    #[test]
    fn interpolate_replaces_known_placeholders_once_and_keeps_unknown_ones() {
        assert_eq!(
            interpolate(
                "HTTP {status}：{body}",
                &[("status", "500"), ("body", "boom")]
            ),
            "HTTP 500：boom"
        );
        assert_eq!(interpolate("{missing}", &[]), "{missing}");
        assert_eq!(interpolate("{bad-name}", &[]), "{bad-name}");
        assert_eq!(
            interpolate("{name} {name}", &[("name", "{other}"), ("other", "x")]),
            "{other} {other}"
        );
        assert_eq!(interpolate("plain", &[]), "plain");
    }

    #[test]
    fn render_localizes_text_and_nested_messages() {
        let message = Message::new("core.connect.protocol.http_status")
            .text("status", "500")
            .text("body", "boom");
        assert_eq!(message.render(Locale::ZhCn), "HTTP 500：boom");
        assert_eq!(message.render(Locale::En), "HTTP 500: boom");

        let nested = Message::new("core.connect.rejected")
            .text("code", "denied")
            .message(
                "message",
                Message::new("core.connect.diagnostic").text("error", "--nope"),
            );
        assert_eq!(nested.render(Locale::ZhCn), "拒绝（denied）：--nope");
        assert_eq!(nested.render(Locale::En), "Rejected (denied): --nope");
    }

    #[test]
    fn render_keeps_missing_arguments_and_missing_keys() {
        let missing_arg = Message::new("core.connect.rejected");
        assert_eq!(
            missing_arg.render(Locale::ZhCn),
            "拒绝（{code}）：{message}"
        );
        assert_eq!(
            missing_arg.render(Locale::En),
            "Rejected ({code}): {message}"
        );
        assert_eq!(
            Message::new("core.missing").render(Locale::En),
            "core.missing"
        );
    }

    #[test]
    fn message_is_clone_debug_and_comparable() {
        let message = Message::new("core.connect.rejected").text("code", "denied");
        let copy = message.clone();
        assert_eq!(message, copy);
        assert!(format!("{message:?}").contains("core.connect.rejected"));
    }
}
