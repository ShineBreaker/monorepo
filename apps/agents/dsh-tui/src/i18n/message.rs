//! 结构化本地化消息：key 加具名参数（文本或嵌套消息），渲染时按语言递归插值。

use crate::i18n::locale::Locale;
use crate::i18n::render_template;

/// 可在界面或 CLI 展示的结构化消息；`key` 必须是字典里的字面量。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalizedMessage {
    pub key: &'static str,
    pub args: Vec<(&'static str, Argument)>,
}

/// 具名参数的值：普通文本，或可递归渲染的另一条本地化消息。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Argument {
    Text(String),
    Message(Box<LocalizedMessage>),
}

impl LocalizedMessage {
    pub fn new(key: &'static str) -> Self {
        Self {
            key,
            args: Vec::new(),
        }
    }

    pub fn text(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.args.push((name, Argument::Text(value.into())));
        self
    }

    pub fn message(mut self, name: &'static str, nested: LocalizedMessage) -> Self {
        self.args.push((name, Argument::Message(Box::new(nested))));
        self
    }

    /// 按 `locale` 渲染模板并递归替换 `{name}` 占位符；缺参或命名非法时保留原样。
    pub fn render(&self, locale: Locale) -> String {
        let template = render_template(locale, self.key);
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

impl Argument {
    fn render(&self, locale: Locale) -> String {
        match self {
            Self::Text(value) => value.clone(),
            Self::Message(nested) => nested.render(locale),
        }
    }
}

/// 实现者提供可本地化的结构化消息，供展示点按当前语言渲染。
pub trait Localizable {
    fn localize(&self) -> LocalizedMessage;
}

/// 用 `{[a-z0-9_]+}` 命名的占位符做单趟替换：缺参或命名非法时原样保留，已替换文本不再展开。
pub(crate) fn interpolate(template: &str, args: &[(&str, &str)]) -> String {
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
    use crate::i18n::Locale;

    #[test]
    fn render_localizes_text_and_nested_messages() {
        let message = LocalizedMessage::new("core.connect.protocol.http_status")
            .text("status", "500")
            .text("body", "boom");
        assert_eq!(message.render(Locale::ZhCn), "HTTP 500：boom");
        assert_eq!(message.render(Locale::En), "HTTP 500: boom");

        let nested = LocalizedMessage::new("core.connect.rejected")
            .text("code", "denied")
            .message(
                "message",
                LocalizedMessage::new("core.connect.diagnostic").text("error", "--nope"),
            );
        assert_eq!(
            nested.render(Locale::ZhCn),
            "DSH 拒绝了请求（denied）：--nope"
        );
        assert_eq!(
            nested.render(Locale::En),
            "DSH rejected the request (denied): --nope"
        );
    }

    #[test]
    fn missing_arguments_and_keys_stay_visible() {
        let missing_arg = LocalizedMessage::new("core.connect.rejected");
        assert_eq!(
            missing_arg.render(Locale::ZhCn),
            "DSH 拒绝了请求（{code}）：{message}"
        );
        assert_eq!(
            missing_arg.render(Locale::En),
            "DSH rejected the request ({code}): {message}"
        );
        let missing_key = LocalizedMessage::new("core.missing.key");
        assert_eq!(missing_key.render(Locale::En), "core.missing.key");
    }

    #[test]
    fn interpolation_ignores_extra_arguments_and_does_not_reexpand_values() {
        assert_eq!(
            interpolate(
                "A {first} B {second} A {first}",
                &[("first", "1"), ("second", "2"), ("extra", "3")]
            ),
            "A 1 B 2 A 1"
        );
        assert_eq!(
            interpolate("{first}", &[("first", "{second}"), ("second", "2")]),
            "{second}"
        );
        assert_eq!(
            interpolate("{First} {} {a-b} {ok}", &[("ok", "值")]),
            "{First} {} {a-b} 值"
        );
        assert_eq!(
            interpolate("没有占位符 { 和 }", &[("x", "y")]),
            "没有占位符 { 和 }"
        );
    }
}
