//! 内置斜杠命令与全局命令面板共用的命令表、模糊过滤与展示行。

use super::fuzzy::fuzzy_match;
use crate::i18n;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinCommand {
    New,
    Clear,
    Sessions,
    Resume,
    Search,
    Rename,
    Fork,
    Archive,
    Pin,
    Models,
    Model,
    Effort,
    Copy,
    Export,
    Editor,
    Details,
    Open,
    Sidebar,
    Theme,
    Mode,
    Help,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerRow {
    pub label: String,
    pub detail: String,
    pub badge: String,
    pub value: String,
    pub command: Option<BuiltinCommand>,
}

impl BuiltinCommand {
    pub const ALL: [Self; 22] = [
        Self::New,
        Self::Clear,
        Self::Sessions,
        Self::Resume,
        Self::Search,
        Self::Rename,
        Self::Fork,
        Self::Archive,
        Self::Pin,
        Self::Models,
        Self::Model,
        Self::Effort,
        Self::Copy,
        Self::Export,
        Self::Editor,
        Self::Details,
        Self::Open,
        Self::Sidebar,
        Self::Theme,
        Self::Mode,
        Self::Help,
        Self::Quit,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Clear => "clear",
            Self::Sessions => "sessions",
            Self::Resume => "resume",
            Self::Search => "search",
            Self::Rename => "rename",
            Self::Fork => "fork",
            Self::Archive => "archive",
            Self::Pin => "pin",
            Self::Models => "models",
            Self::Model => "model",
            Self::Effort => "effort",
            Self::Copy => "copy",
            Self::Export => "export",
            Self::Editor => "editor",
            Self::Details => "details",
            Self::Open => "open",
            Self::Sidebar => "sidebar",
            Self::Theme => "theme",
            Self::Mode => "mode",
            Self::Help => "help",
            Self::Quit => "quit",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.name() == name)
    }

    pub fn description(self) -> String {
        match self {
            Self::New => i18n::t("tui.command.new"),
            Self::Clear => i18n::t("tui.command.clear"),
            Self::Sessions => i18n::t("tui.command.sessions"),
            Self::Resume => i18n::t("tui.command.resume"),
            Self::Search => i18n::t("tui.command.search"),
            Self::Rename => i18n::t("tui.command.rename"),
            Self::Fork => i18n::t("tui.command.fork"),
            Self::Archive => i18n::t("tui.command.archive"),
            Self::Pin => i18n::t("tui.command.pin"),
            Self::Models => i18n::t("tui.command.models"),
            Self::Model => i18n::t("tui.command.model"),
            Self::Effort => i18n::t("tui.command.effort"),
            Self::Copy => i18n::t("tui.command.copy"),
            Self::Export => i18n::t("tui.command.export"),
            Self::Editor => i18n::t("tui.command.editor"),
            Self::Details => i18n::t("tui.command.details"),
            Self::Open => i18n::t("tui.command.open"),
            Self::Sidebar => i18n::t("tui.command.sidebar"),
            Self::Theme => i18n::t("tui.command.theme"),
            Self::Mode => i18n::t("tui.command.mode"),
            Self::Help => i18n::t("tui.command.help"),
            Self::Quit => i18n::t("tui.command.quit"),
        }
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            Self::New => "Ctrl+N",
            Self::Clear => "—",
            Self::Sessions => "Ctrl+S",
            Self::Resume => "Ctrl+X l",
            Self::Search => "Ctrl+X s",
            Self::Rename => "Ctrl+X r",
            Self::Fork => "Ctrl+X f",
            Self::Archive => "Ctrl+X a",
            Self::Pin => "Ctrl+X p",
            Self::Models => "Ctrl+G",
            Self::Model => "Ctrl+G",
            Self::Effort => "Ctrl+X t",
            Self::Copy => "Ctrl+X c",
            Self::Export => "Ctrl+X x",
            Self::Editor => "Ctrl+X e",
            Self::Details => "Ctrl+X d",
            Self::Open => "Ctrl+O",
            Self::Sidebar => "Ctrl+B",
            Self::Theme => "/theme",
            Self::Mode => "Ctrl+T",
            Self::Help => "F1",
            Self::Quit => "Ctrl+Q",
        }
    }

    pub fn slash_row(self) -> PickerRow {
        PickerRow {
            label: format!("/{}", self.name()),
            detail: self.description(),
            badge: String::new(),
            value: self.name().to_owned(),
            command: Some(self),
        }
    }
}

/// 命令面板条目：全部内置命令按名称/说明/快捷键模糊匹配，高分在前。
pub fn palette_rows(query: &str) -> Vec<PickerRow> {
    let mut scored: Vec<(i32, usize, PickerRow)> = BuiltinCommand::ALL
        .into_iter()
        .enumerate()
        .filter_map(|(index, command)| {
            let name = command.name();
            let description = command.description();
            let shortcut = command.shortcut().to_owned();
            let score = fuzzy_match(query, name)
                .map(|score| score + 40)
                .or_else(|| fuzzy_match(query, &description).map(|score| score + 10))
                .or_else(|| fuzzy_match(query, &shortcut))
                .or_else(|| query.trim().is_empty().then_some(0))?;
            Some((
                score,
                index,
                PickerRow {
                    label: name.to_owned(),
                    detail: description,
                    badge: shortcut,
                    value: name.to_owned(),
                    command: Some(command),
                },
            ))
        })
        .collect();
    scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    scored.into_iter().map(|(_, _, row)| row).collect()
}
