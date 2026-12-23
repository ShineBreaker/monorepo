//! Mermaid 图表终端渲染模块（独立子模块）。
//!
//! 来源：anomalyco/opencode `packages/cli-rs/crates/mermaid`（MIT 许可证，Copyright (c) 2025 opencode）。
//! 本目录保留核心解析与绘制逻辑（`core` / `flowchart` / `sequence` / `state` / `timeline` /
//! `gitgraph` / `gantt` / `palette` / `render`），去掉了对 opencode 插件 ABI 的依赖：
//! 用本地 `core::color::Rgba` 替代 `opencode_plugin_abi::Rgba`，以 `palette::from_theme_palette`
//! 从本项目的 `crate::tui::theme::Palette` 构造 Mermaid 调色板，不再包含 `plugin.rs` 插件接线。
//! 原 MIT 许可证全文见本目录 `LICENSE`。
//!
//! Renders Mermaid fences in the transcript as styled terminal cells.
// Bounds checks keep TS's inclusive `right = left + width - 1` form, so each condition reads as its source.
#![allow(
    clippy::int_plus_one,
    reason = "Bounded checks keep TypeScript's inclusive `right = left + width - 1` form, so each condition reads as its source"
)]

pub mod core;
pub mod flowchart;
pub mod gantt;
pub mod gitgraph;
pub mod palette;
pub mod render;
pub mod sequence;
pub mod state;
pub mod timeline;

pub use core::color::Rgba;
pub use palette::Palette;
pub use render::{draws, render, Diagram, Rendered, Run};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Flowchart,
    Sequence,
    State,
    Timeline,
    GitGraph,
    Gantt,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Flowchart => "flowchart",
            Self::Sequence => "sequence",
            Self::State => "state",
            Self::Timeline => "timeline",
            Self::GitGraph => "gitGraph",
            Self::Gantt => "gantt",
        }
    }
}

/// An otherwise valid diagram contains syntax this renderer does not support (TS `MermaidSyntaxError`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError {
    pub kind: Kind,
    /// 1-based.
    pub line: usize,
    pub source: String,
    pub reason: String,
}

impl SyntaxError {
    pub fn new(kind: Kind, line: usize, source: &str, reason: &str) -> Self {
        Self {
            kind,
            line,
            source: source.to_string(),
            reason: reason.to_string(),
        }
    }

    pub fn unsupported(kind: Kind, line: usize, source: &str) -> Self {
        Self::new(kind, line, source, "Unsupported syntax")
    }
}

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} in {} diagram at line {}: \"{}\"",
            self.reason,
            self.kind.name(),
            self.line,
            self.source
        )
    }
}

/// Detects the diagram kind from its first meaningful line.
pub fn detect(content: &str) -> Option<Kind> {
    if flowchart::parser::is_flowchart(content) {
        return Some(Kind::Flowchart);
    }
    if gantt::is_gantt(content) {
        return Some(Kind::Gantt);
    }
    if gitgraph::is_gitgraph(content) {
        return Some(Kind::GitGraph);
    }
    if sequence::parser::is_sequence(content) {
        return Some(Kind::Sequence);
    }
    if state::parser::is_state(content) {
        return Some(Kind::State);
    }
    if timeline::is_timeline(content) {
        return Some(Kind::Timeline);
    }
    None
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::palette::from_theme_palette;
    use super::{draws, render, Kind, Rendered};
    use crate::tui::theme::DARK;

    fn palette() -> super::Palette {
        from_theme_palette(&DARK)
    }

    /// 从 opencode `tests/all/limits.rs` 移植的敌意图表：必须在限定时间内给出确定结果而不崩溃。
    #[test]
    fn hostile_diagrams_end_promptly() {
        let palette = palette();
        // A hundred parallel labeled transitions out of a choice, in a composite state with a note.
        let labels = format!(
            "stateDiagram-v2\n  [*] --> Processing\n  state Processing {{\n    [*] --> Validate\n    Validate --> Decision\n    \
             state Decision <<choice>>\n    Decision --> Accepted: valid\n    Decision --> Rejected: invalid\n    \
             Accepted --> [*]\n    Rejected --> [*]\n  }}\n  note right of Processing\n    Validation and routing happen\n    \
             inside this composite state.\n  end note\n  Processing --> Complete\n  Complete --> [*]\n{}",
            "  Decision --> Rejected: invalid\n".repeat(96)
        );
        for (source, drawn) in [
            // Groups nested in one of their own ID, by way of another group.
            (
                "flowchart LR\n  subgraph Y\n    subgraph X\n      A\n    end\n  end\n  subgraph X\n    subgraph Y\n      B\n    end\n  end",
                false,
            ),
            ("stateDiagram-v2\n  state X {\n    state X {\n      A --> B\n    }\n  }", false),
            // A side route that leaves on the row it arrives on.
            (
                "stateDiagram-v2\n  state Session {\n    state Open {\n      [*] --> Clean\n      Clean --> Dirty: edit\n      \
                 Dirty --> Clean: save\n    }\n  }\n  Session --> [*]\n  Clean😀 --> Dirty: edit\n  Clean --> Dirty: edit",
                true,
            ),
            // A Gantt axis whose steps no longer move its dates.
            ("gantt\n  dateFormat x\n  a :t1, 1e300, 1e300", true),
            (&labels, true),
        ] {
            let started = Instant::now();
            let rendered = render(source, 120, &palette);
            let ended =
                if drawn { matches!(rendered, Rendered::Diagram(_)) } else { matches!(rendered, Rendered::Syntax { .. }) };
            assert!(ended, "{source}");
            assert!(started.elapsed() < Duration::from_secs(8), "{:?}: {source}", started.elapsed());
        }
    }

    /// 从 opencode `tests/all/limits.rs` 移植：横向放得下时保留水平绘制，折叠失败时才回退代码。
    #[test]
    fn a_state_layout_that_fails_to_fold_keeps_the_horizontal_drawing() {
        let palette = palette();
        let crowded = |direction: &str| {
            format!(
                "stateDiagram-v2\n  direction {direction}\n  AcceptingJobs --> Done\n  AcceptingJobs --> AcceptingJobs: waiting \
                 for job\n  note right of AcceptingJobs: {}<br/>1<br/>2<br/>3<br/>4",
                "x".repeat(500)
            )
        };
        let composites = "stateDiagram-v2\n  direction LR\n  state \"left\" as left {\n    done --> [*]\n  }\n  \
                          state \"right\" as right {\n    [*] --> pending\n    failed --> [*]\n  }";
        assert!(matches!(
            render(&crowded("LR"), 80, &palette),
            Rendered::Diagram(_)
        ));
        assert!(matches!(
            render(&crowded("TB"), 80, &palette),
            Rendered::Code
        ));
        assert!(matches!(render(composites, 80, &palette), Rendered::Code));
        // A label of only line breaks must not panic.
        assert!(matches!(
            render("stateDiagram-v2\n  A --> B: <br/>", 80, &palette),
            Rendered::Diagram(_)
        ));
    }

    /// 从 opencode `tests/all/markdown.rs` 移植的流式行为：可解析的前缀继续绘制，否则回退代码。
    #[test]
    fn streaming_fence_keeps_prefix_or_falls_back_to_code() {
        let palette = palette();
        let good = "flowchart LR\n  A --> B";
        assert!(matches!(render(good, 80, &palette), Rendered::Diagram(_)));
        // 不支持的语句后还有更多行：没有可用前缀，调用方回退为代码块。
        let broken = "flowchart LR\n  A --> B\n  C((circle))\n  B --> C";
        assert!(matches!(
            render(broken, 80, &palette),
            Rendered::Code | Rendered::Syntax { prefix: None, .. }
        ));
        // 最后一条语句不完整且其后无内容：只绘制出错之前的行。
        let tail = "flowchart LR\n  A --> B\n  C((cir";
        assert!(matches!(
            render(tail, 80, &palette),
            Rendered::Syntax {
                kind: Kind::Flowchart,
                prefix: Some(_)
            }
        ));
        // 裸标题不产生任何行，仍显示代码。
        assert!(!draws("gitGraph\n\nnotACommand", 80));
        assert!(draws("gitGraph\n  commit\n\nnotACommand", 80));
        // 其他图类型的语法错误同样不产生前缀。
        let sequence = "sequenceDiagram\n  A->>B: hi\n  bogus line\n  B->>A: ok";
        assert!(matches!(
            render(sequence, 80, &palette),
            Rendered::Code | Rendered::Syntax { prefix: None, .. }
        ));
    }
}
