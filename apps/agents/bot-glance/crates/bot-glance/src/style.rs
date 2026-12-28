//! 应用样式表安装与统一弹窗设计系统（遵循仓库根 `docs/DESIGN.md`）。
//!
//! 所有弹窗与原生浮层（快捷输入 / One Step、大爆炸 Big Bang、会话提醒条 Toast、
//! 桌宠气泡、右键 PopoverMenu、关于浮卡、主窗口状态/引导/查找条）共用同一套
//! 明暗双模高对比度**无边框实心表面分层**令牌（依靠色阶、留白、圆角与矢量图标区分层级，
//! 不使用任何线框组件），并保持明暗双模 WCAG 2.2 AA 对比度与清晰的键盘焦点环。

use gtk4::prelude::*;
use std::cell::OnceCell;

/// 明暗双模共享语义色板（严格遵循 `docs/DESIGN.md`：90% 中性实心面 / 9% 单色阶文字 / ≤1% 强调与语义色，
/// 所有文字均为纯实色，不靠降低透明度制造灰字，双模均满足 WCAG 2.2 AA 对比度）。
#[derive(Clone, Copy, Debug)]
struct SurfaceTokens {
    surface: &'static str,
    surface_subtle: &'static str,
    surface_focus: &'static str,
    surface_hover: &'static str,
    surface_raised: &'static str,
    surface_raised_hover: &'static str,
    segment_track: &'static str,
    switch_off: &'static str,
    switch_off_hover: &'static str,
    divider: &'static str,
    ink: &'static str,
    ink_secondary: &'static str,
    ink_muted: &'static str,
    accent: &'static str,
    accent_hover: &'static str,
    accent_ink: &'static str,
    accent_soft: &'static str,
    accent_soft_hover: &'static str,
    on_accent: &'static str,
    success: &'static str,
    warning: &'static str,
    error: &'static str,
}

const LIGHT: SurfaceTokens = SurfaceTokens {
    surface: "#ffffff",
    surface_subtle: "#f2f4f8",
    surface_focus: "#ebeff7",
    surface_hover: "#e5e9f2",
    surface_raised: "#ffffff",
    surface_raised_hover: "#f4f6fa",
    segment_track: "#e8ecf4",
    switch_off: "#7c879b",
    switch_off_hover: "#677388",
    divider: "alpha(#0f172a, 0.08)",
    ink: "#161920",
    ink_secondary: "#4b5262",
    ink_muted: "#576070",
    accent: "#1d4ed8",
    accent_hover: "#1e40af",
    accent_ink: "#1d4ed8",
    accent_soft: "alpha(#1d4ed8, 0.10)",
    accent_soft_hover: "alpha(#1d4ed8, 0.16)",
    on_accent: "#ffffff",
    success: "#15803d",
    warning: "#b45309",
    error: "#dc2626",
};

const DARK: SurfaceTokens = SurfaceTokens {
    surface: "#1b1e25",
    surface_subtle: "#252933",
    surface_focus: "#2b303d",
    surface_hover: "#313746",
    surface_raised: "#2d323e",
    surface_raised_hover: "#353b49",
    segment_track: "#16181e",
    switch_off: "#6b768d",
    switch_off_hover: "#75819a",
    divider: "alpha(#ffffff, 0.09)",
    ink: "#f1f3f7",
    ink_secondary: "#b8bfcc",
    ink_muted: "#959eab",
    accent: "#2563eb",
    accent_hover: "#1d4ed8",
    accent_ink: "#93c5fd",
    accent_soft: "alpha(#3b82f6, 0.18)",
    accent_soft_hover: "alpha(#3b82f6, 0.28)",
    on_accent: "#ffffff",
    success: "#34d399",
    warning: "#f59e0b",
    error: "#f87171",
};

fn themed_rules(t: SurfaceTokens) -> String {
    format!(
        r#"
.dsh-popup-card,
.dsh-prompt-card,
.dsh-toast-card,
.dsh-bigbang-card,
.dsh-about-card {{
    background-color: {surface};
    color: {ink};
    border: none;
    box-shadow: none;
}}
.dsh-prompt-card.drag-over,
.dsh-bigbang-card.drag-over {{
    background-color: {surface_focus};
}}
.dsh-popup-title {{ color: {ink}; }}
.dsh-popup-subtitle,
.dsh-popup-muted {{ color: {ink_secondary}; }}
.dsh-popup-hint {{ color: {ink_muted}; }}
button.dsh-btn-primary,
button.dsh-prompt-send,
.dsh-btn-primary,
.dsh-prompt-send {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {accent};
    color: {on_accent};
}}
button.dsh-btn-primary:hover:not(:disabled),
button.dsh-prompt-send:hover:not(:disabled),
.dsh-btn-primary:hover:not(:disabled),
.dsh-prompt-send:hover:not(:disabled) {{
    background-image: none;
    background-color: {accent_hover};
    color: {on_accent};
}}
button.dsh-btn-primary:disabled,
button.dsh-prompt-send:disabled,
.dsh-btn-primary:disabled,
.dsh-prompt-send:disabled {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink_muted};
}}
button.dsh-btn-secondary,
button.dsh-prompt-open,
button.dsh-prompt-new-chat,
.dsh-btn-secondary,
.dsh-prompt-open,
.dsh-prompt-new-chat {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.dsh-btn-secondary:hover:not(:disabled),
button.dsh-prompt-open:hover:not(:disabled),
button.dsh-prompt-new-chat:hover:not(:disabled),
.dsh-btn-secondary:hover:not(:disabled),
.dsh-prompt-open:hover:not(:disabled),
.dsh-prompt-new-chat:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
}}
button.dsh-btn-secondary:disabled,
.dsh-btn-secondary:disabled {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink_muted};
}}
button.dsh-btn-ghost,
.dsh-btn-ghost {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
button.dsh-btn-ghost:hover:not(:disabled),
.dsh-btn-ghost:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
button.dsh-btn-icon,
button.dsh-prompt-close,
button.dsh-toast-close,
.dsh-btn-icon,
.dsh-prompt-close,
.dsh-toast-close {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
button.dsh-btn-icon:hover:not(:disabled),
button.dsh-prompt-close:hover:not(:disabled),
button.dsh-toast-close:hover:not(:disabled),
.dsh-btn-icon:hover:not(:disabled),
.dsh-prompt-close:hover:not(:disabled),
.dsh-toast-close:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
button.dsh-btn-icon-tonal,
.dsh-btn-icon-tonal {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink_secondary};
}}
button.dsh-btn-icon-tonal:hover:not(:disabled),
.dsh-btn-icon-tonal:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
.dsh-popup-card button:focus-visible,
.dsh-prompt-card button:focus-visible,
.dsh-bigbang-card button:focus-visible,
.dsh-toast-card button:focus-visible,
.dsh-about-card button:focus-visible,
.dsh-find-bar button:focus-visible,
.dsh-find-bar entry:focus-visible,
.dsh-bigbang-preview:focus-visible,
.dsh-status-card button:focus-visible {{
    outline: 2px solid {accent};
    outline-offset: 2px;
}}
button.dsh-chip,
button.dsh-prompt-chip,
.dsh-chip,
.dsh-prompt-chip {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.dsh-chip:hover,
button.dsh-prompt-chip:hover,
.dsh-chip:hover,
.dsh-prompt-chip:hover {{
    background-image: none;
    background-color: {surface_hover};
}}
button.dsh-chip-action,
.dsh-chip-action {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.dsh-chip-action:hover:not(:disabled),
.dsh-chip-action:hover:not(:disabled) {{
    background-image: none;
    background-color: {accent_soft_hover};
    color: {accent_ink};
}}
button.dsh-chip-token,
.dsh-chip-token {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.dsh-chip-token:hover,
.dsh-chip-token:hover {{
    background-image: none;
    background-color: {surface_hover};
}}
button.dsh-chip-token.is-selected,
.dsh-chip-token.is-selected {{
    background-image: none;
    border: none;
    background-color: {accent};
    color: {on_accent};
}}
button.dsh-chip-token.is-selected:hover,
.dsh-chip-token.is-selected:hover {{
    background-image: none;
    background-color: {accent_hover};
    color: {on_accent};
}}
.dsh-route-pill {{
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink_secondary};
}}
.dsh-route-pill.is-bot {{
    border: none;
    background-color: {accent_soft};
    color: {accent_ink};
}}
.dsh-segmented {{
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
}}
.dsh-segmented button {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
.dsh-segmented button:hover {{
    background-image: none;
    color: {ink};
}}
.dsh-segmented button.is-active {{
    background-image: none;
    background-color: {surface};
    color: {ink};
}}
.dsh-prompt-text {{
    border: none;
    box-shadow: none;
    outline: none;
    background-color: {surface_subtle};
}}
.dsh-prompt-text:focus-within {{
    border: none;
    box-shadow: none;
    outline: none;
    background-color: {surface_focus};
}}
.dsh-prompt-input,
.dsh-prompt-input text {{
    color: {ink};
    caret-color: {accent};
}}
.dsh-prompt-status {{ color: {ink_secondary}; }}
.dsh-prompt-status.dsh-prompt-error {{ color: {error}; }}
entry.dsh-bigbang-preview,
.dsh-bigbang-preview {{
    background-image: none;
    border: none;
    box-shadow: none;
    outline: none;
    background-color: {surface_subtle};
    color: {ink};
    caret-color: {accent};
}}
entry.dsh-bigbang-preview:focus-within,
.dsh-bigbang-preview:focus-within {{
    border: none;
    box-shadow: none;
    background-color: {surface_focus};
}}
.dsh-toast-accent {{ background-color: {accent}; }}
.dsh-toast-accent.is-needs-input {{ background-color: {warning}; }}
.dsh-toast-accent.is-error {{ background-color: {error}; }}
.dsh-toast-accent.is-done {{ background-color: {success}; }}
.dsh-toast-accent.is-info {{ background-color: {accent}; }}
.dsh-toast-title {{ color: {ink}; }}
.dsh-toast-status {{ color: {ink_secondary}; }}
.dsh-toast-badge {{
    border: none;
    background-color: {surface_subtle};
    color: {ink_secondary};
}}
.dsh-pet-bubble {{
    background-color: {surface};
    color: {ink};
    border: none;
    box-shadow: none;
}}
.dsh-pet-progress {{
    background-color: {surface};
    color: {ink};
    border: none;
    box-shadow: none;
    border-radius: 12px;
    padding: 6px 10px;
}}
.dsh-pet-progress-title {{ color: {ink_secondary}; font-size: 12px; }}
.dsh-pet-progress-toggle {{
    background-color: {surface};
    color: {ink_secondary};
    border: none;
    box-shadow: none;
    border-radius: 10px;
    padding: 2px 10px;
    margin-top: 4px;
    font-size: 12px;
}}
.dsh-pet-progress-toggle:hover {{ background-color: {surface_hover}; color: {ink}; }}
.dsh-pet-progress-collapse {{
    background: none;
    color: {accent_ink};
    border: none;
    box-shadow: none;
    border-radius: 8px;
    padding: 2px 8px;
    font-size: 12px;
}}
.dsh-pet-progress-collapse:hover {{ background-color: {surface_hover}; color: {ink}; }}
.dsh-pet-progress-step {{ font-size: 12px; color: {ink}; }}
.dsh-pet-progress-step.is-done {{ color: {ink_muted}; }}
.dsh-pet-progress-step.is-current {{ color: {accent_ink}; }}
.dsh-pet-progress-marker {{ color: {ink_secondary}; }}
.dsh-pet-progress-step.is-done .dsh-pet-progress-marker {{ color: {success}; }}
.dsh-pet-progress-step.is-current .dsh-pet-progress-marker {{ color: {accent_ink}; }}
popover.dsh-popover > contents {{
    background-color: {surface};
    color: {ink};
    border: none;
    box-shadow: none;
}}
popover.dsh-popover modelbutton {{ color: {ink}; }}
popover.dsh-popover modelbutton:hover,
popover.dsh-popover modelbutton:selected {{
    background-color: {surface_hover};
    color: {ink};
}}
.dsh-pet-meme-picker {{ padding: 6px; }}
.dsh-pet-meme-picker button {{
    padding: 4px;
    border: none;
    box-shadow: none;
    border-radius: 9px;
    background: none;
}}
.dsh-pet-meme-picker button:hover {{ background-color: {surface_hover}; }}
popover.dsh-popover separator {{ background-color: {divider}; }}
.dsh-find-bar {{
    background-color: {surface};
    color: {ink};
    border: none;
    box-shadow: none;
}}
entry.dsh-find-entry,
.dsh-find-entry {{
    background-image: none;
    border: none;
    box-shadow: none;
    outline: none;
    background-color: {surface_subtle};
    color: {ink};
    caret-color: {accent};
}}
entry.dsh-find-entry:focus-within,
.dsh-find-entry:focus-within {{
    border: none;
    box-shadow: none;
    background-color: {surface_focus};
}}
.dsh-find-count {{ color: {ink_muted}; }}
.dsh-settings-window {{ background-color: {surface}; color: {ink}; }}
.dsh-settings-nav {{ background-color: {surface_subtle}; }}
.dsh-settings-nav-item {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
.dsh-settings-nav-item:hover {{
    background-color: {surface_hover};
    color: {ink};
}}
.dsh-settings-nav-item.is-active {{
    background-color: {surface_raised};
    color: {ink};
}}
.dsh-settings-nav-group {{ color: {ink_muted}; }}
.dsh-settings-nav-tile {{ background-color: {surface_raised}; color: {ink_secondary}; }}
.dsh-settings-nav-item:hover .dsh-settings-nav-tile {{
    background-color: {surface_raised_hover};
    color: {ink};
}}
.dsh-settings-nav-item.is-active .dsh-settings-nav-tile {{
    background-color: {accent_soft};
    color: {accent_ink};
}}
.dsh-settings-page-icon {{
    background-color: {accent_soft};
    color: {accent_ink};
}}
.dsh-settings-description {{ color: {ink_muted}; }}
.dsh-settings-section-icon,
.dsh-settings-row-icon,
.dsh-settings-preview-stage {{ background-color: {surface_raised}; color: {ink_secondary}; }}
.dsh-settings-hero,
.dsh-settings-preview-stage {{ background-color: {surface_raised}; }}
.dsh-settings-stat {{ color: {ink}; }}
.dsh-settings-preview-caption {{ color: {ink_secondary}; }}
.dsh-quota-hero {{ background-color: {surface_raised}; }}
.dsh-quota-track {{ background-color: {segment_track}; }}
.dsh-quota-fill {{ color: {accent}; }}
.dsh-quota-fill.is-warning {{ color: {warning}; }}
.dsh-quota-fill.is-empty {{ color: {error}; }}
.dsh-quota-marks {{ color: {ink_secondary}; }}
.dsh-lines-sample {{ background-color: {surface_raised}; color: {ink}; }}
.dsh-lines-code {{ background-color: {surface_raised}; color: {ink_secondary}; }}
.dsh-pet-tail {{ color: {surface}; }}
.dsh-settings-section .dsh-btn-secondary,
.dsh-settings-section button.dsh-btn-secondary {{
    background-image: none;
    background-color: {surface_raised};
    color: {ink};
}}
.dsh-settings-section .dsh-btn-secondary:hover:not(:disabled),
.dsh-settings-section button.dsh-btn-secondary:hover:not(:disabled) {{
    background-color: {surface_raised_hover};
}}
.dsh-settings-section .dsh-btn-secondary:disabled,
.dsh-settings-section button.dsh-btn-secondary:disabled {{
    background-color: {surface_raised};
    color: {ink_muted};
}}
.dsh-settings-section .dsh-settings-danger,
.dsh-settings-section button.dsh-settings-danger {{
    background-color: {surface_raised};
    color: {error};
}}
.dsh-settings-section .dsh-settings-danger:hover:not(:disabled),
.dsh-settings-section button.dsh-settings-danger:hover:not(:disabled) {{
    background-color: {surface_raised_hover};
    color: {error};
}}
.dsh-settings-section .dsh-segmented {{
    background-color: {segment_track};
}}
.dsh-settings-section .dsh-segmented button.is-active {{
    background-color: {surface_raised};
    color: {ink};
}}
.dsh-settings-section .dsh-chip-token,
.dsh-settings-section button.dsh-chip-token {{
    background-image: none;
    background-color: {surface_raised};
    color: {ink};
}}
.dsh-settings-section .dsh-chip-token:hover,
.dsh-settings-section button.dsh-chip-token:hover {{
    background-color: {surface_raised_hover};
}}
.dsh-settings-section .dsh-chip-token.is-selected,
.dsh-settings-section button.dsh-chip-token.is-selected {{
    background-image: none;
    background-color: {accent};
    color: {on_accent};
}}
.dsh-settings-section {{
    background-color: {surface_subtle};
    color: {ink};
}}
.dsh-settings-title,
.dsh-settings-heading,
.dsh-settings-body {{ color: {ink}; }}
.dsh-settings-muted {{ color: {ink_muted}; }}
.dsh-settings-error {{ color: {error}; }}
.dsh-settings-success {{ color: {success}; }}
.dsh-settings-error-box {{ background-color: {surface_focus}; }}
.dsh-settings-danger,
button.dsh-settings-danger {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {error};
}}
button.dsh-settings-danger:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
    color: {error};
}}
.dsh-settings-dialog button.dsh-settings-danger {{
    background-image: none;
    background-color: {error};
    color: {surface};
}}
entry.dsh-settings-entry,
.dsh-settings-entry {{
    background-image: none;
    border: none;
    box-shadow: none;
    outline: none;
    background-color: {surface_raised};
    color: {ink};
    caret-color: {accent};
}}
entry.dsh-settings-entry:focus-within,
.dsh-settings-entry:focus-within {{
    border: none;
    box-shadow: none;
    background-color: {surface_focus};
}}
.dsh-settings-window spinbutton {{
    background-image: none;
    border: none;
    box-shadow: none;
    outline: none;
    background-color: {surface_raised};
    color: {ink};
}}
.dsh-settings-window spinbutton:focus-within {{
    border: none;
    box-shadow: none;
    background-color: {surface_focus};
}}
.dsh-settings-window spinbutton > text {{
    background-image: none;
    background-color: transparent;
    border: none;
    box-shadow: none;
    outline: none;
    color: {ink};
    caret-color: {accent};
}}
.dsh-settings-window spinbutton > button {{
    background-image: none;
    background-color: transparent;
    border: none;
    box-shadow: none;
    outline: none;
    color: {ink_secondary};
}}
.dsh-settings-window spinbutton > button:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
.dsh-settings-window spinbutton > button:active {{
    background-image: none;
    background-color: {surface_focus};
    color: {ink};
}}
.dsh-settings-window spinbutton > button:disabled {{
    color: {ink_muted};
    opacity: 0.45;
}}
switch.dsh-settings-switch {{
    background-image: none;
    border: none;
    box-shadow: none;
    outline: none;
    background-color: {switch_off};
    color: transparent;
}}
switch.dsh-settings-switch:hover:not(:checked):not(:disabled) {{
    background-color: {switch_off_hover};
}}
switch.dsh-settings-switch:checked {{
    background-image: none;
    background-color: {accent};
}}
switch.dsh-settings-switch:checked:hover:not(:disabled) {{
    background-color: {accent_hover};
}}
switch.dsh-settings-switch:disabled {{
    opacity: 0.48;
}}
switch.dsh-settings-switch > slider {{
    background-image: none;
    border: none;
    background-color: {surface};
    box-shadow: 0 1px 3px alpha(#000000, 0.22);
}}
switch.dsh-settings-switch:checked > slider {{
    background-color: {on_accent};
}}
button.dsh-route-pill:hover:not(:disabled) {{ background-color: {surface_hover}; }}
button.dsh-route-pill.is-bot:hover:not(:disabled) {{ background-color: {accent_soft_hover}; }}
.dsh-target-menu {{
    background-color: {surface};
    color: {ink};
    border: none;
    box-shadow: 0 10px 26px alpha(#000000, 0.16);
}}
button.dsh-target-row,
.dsh-target-row {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink};
}}
button.dsh-target-row:hover,
.dsh-target-row:hover {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
button.dsh-target-row.is-selected,
.dsh-target-row.is-selected {{
    background-image: none;
    background-color: {accent_soft};
    color: {accent_ink};
}}
button.dsh-target-row.is-selected:hover,
.dsh-target-row.is-selected:hover {{
    background-image: none;
    background-color: {accent_soft_hover};
    color: {accent_ink};
}}
.dsh-target-badge {{
    background-color: {surface_subtle};
    color: {ink_muted};
}}
.dsh-target-row.is-selected .dsh-target-badge {{
    background-color: {surface};
    color: {accent_ink};
}}
.dsh-target-check {{ color: {accent_ink}; }}
.dsh-target-divider {{ background-color: {divider}; }}
button.dsh-target-footer,
.dsh-target-footer {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
button.dsh-target-footer:hover,
.dsh-target-footer:hover {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
.dsh-settings-brand {{ color: {ink}; }}
.dsh-settings-version {{ color: {ink_muted}; }}
.dsh-settings-row-divider {{ background-color: {divider}; }}
.dsh-status-pill {{
    background-color: {surface_raised};
    color: {ink_muted};
}}
.dsh-status-pill.is-connected {{
    background-color: {accent_soft};
    color: {accent_ink};
}}
.dsh-status-pill.is-ready {{
    background-color: {surface_raised};
    color: {success};
}}
.dsh-status-pill.is-warning {{
    background-color: {surface_raised};
    color: {warning};
}}
.dsh-status-pill.is-busy {{
    background-color: {accent_soft};
    color: {accent_ink};
}}
.dsh-settings-flow flowboxchild,
.dsh-settings-flow flowboxchild:hover,
.dsh-settings-flow flowboxchild:selected {{
    background-color: transparent;
    border: none;
    box-shadow: none;
    outline: none;
}}
.dsh-choice-card {{
    background-image: none;
    border: none;
    outline: none;
    box-shadow: none;
    background-color: {surface_raised};
    color: {ink};
}}
.dsh-choice-card:hover {{
    background-color: {surface_raised_hover};
}}
.dsh-choice-card.is-selected {{
    background-color: {accent_soft};
    box-shadow: 0 0 0 2px {accent};
}}
.dsh-choice-card.is-selected:hover {{
    background-color: {accent_soft_hover};
}}
.dsh-choice-icon {{
    background-color: {surface_subtle};
    color: {accent_ink};
}}
.dsh-choice-card.is-selected .dsh-choice-icon {{
    background-color: {surface_raised};
}}
.dsh-choice-check {{
    background-color: {accent};
    color: {on_accent};
}}
.dsh-choice-title {{ color: {ink}; }}
.dsh-choice-desc {{ color: {ink_muted}; }}
.dsh-pet-thumb {{
    background-color: {surface_subtle};
    color: {ink_muted};
}}
.dsh-choice-card.is-selected .dsh-pet-thumb {{
    background-color: {surface_raised};
}}
.dsh-empty-state {{
    background-color: {surface_raised};
    color: {ink_muted};
}}
.dsh-backend-mark {{
    background-color: {accent_soft};
    color: {accent_ink};
}}
.dsh-preview-stage {{
    background-color: {surface_raised};
}}
.dsh-size-preview {{ background-color: {accent}; }}
.dsh-opacity-swatch {{ background-color: {accent}; }}
.dsh-settings-expander-label {{ color: {ink_secondary}; }}
.dsh-settings-field-label {{ color: {ink_secondary}; }}
.dsh-settings-value {{ color: {ink_muted}; }}
.dsh-settings-window scale.dsh-settings-scale trough {{
    background-color: {surface_focus};
    border: none;
    box-shadow: none;
    border-radius: 999px;
    min-height: 4px;
}}
.dsh-settings-window scale.dsh-settings-scale highlight {{
    background-color: {accent};
    border: none;
    border-radius: 999px;
    min-height: 4px;
}}
.dsh-settings-window scale.dsh-settings-scale slider {{
    background-image: none;
    background-color: {surface_raised};
    border: 2px solid {accent};
    border-radius: 999px;
    box-shadow: none;
    min-width: 16px;
    min-height: 16px;
}}
.dsh-settings-window button:focus-visible,
.dsh-settings-window entry:focus-visible,
.dsh-settings-window textview:focus-visible {{
    outline: 2px solid {accent};
    outline-offset: 2px;
}}
"#,
        surface = t.surface,
        surface_subtle = t.surface_subtle,
        surface_focus = t.surface_focus,
        surface_hover = t.surface_hover,
        surface_raised = t.surface_raised,
        surface_raised_hover = t.surface_raised_hover,
        segment_track = t.segment_track,
        switch_off = t.switch_off,
        switch_off_hover = t.switch_off_hover,
        divider = t.divider,
        ink = t.ink,
        ink_secondary = t.ink_secondary,
        ink_muted = t.ink_muted,
        accent = t.accent,
        accent_hover = t.accent_hover,
        accent_ink = t.accent_ink,
        accent_soft = t.accent_soft,
        accent_soft_hover = t.accent_soft_hover,
        on_accent = t.on_accent,
        success = t.success,
        warning = t.warning,
        error = t.error,
    )
}

/// 生成全应用共享的统一弹窗与浮层设计系统 CSS（兼容 GTK 4.12+）。
pub fn shared_css() -> String {
    let base = r#"
window.dsh-popup-window,
window.dsh-prompt-window,
window.dsh-toast-window,
window.dsh-bigbang-window,
window.dsh-about-window {
    background-color: transparent;
}
.dsh-popup-card,
.dsh-prompt-card,
.dsh-toast-card,
.dsh-bigbang-card,
.dsh-about-card {
    border-radius: 16px;
    padding: 14px;
    border: none;
    box-shadow: none;
}
.dsh-popup-title { font-size: 14px; font-weight: 600; }
.dsh-popup-subtitle,
.dsh-popup-muted,
.dsh-popup-hint { font-size: 12px; }
.dsh-btn-primary,
.dsh-prompt-send {
    min-height: 34px;
    padding: 4px 14px;
    border: none;
    border-radius: 10px;
    font-size: 13px;
    font-weight: 600;
    box-shadow: none;
    transition: background-color 120ms ease, color 120ms ease;
}
.dsh-btn-primary.dsh-btn-circle,
.dsh-prompt-send.dsh-btn-circle {
    min-width: 34px;
    min-height: 34px;
    padding: 0;
    border-radius: 10px;
}
.dsh-btn-secondary,
.dsh-prompt-open,
.dsh-prompt-new-chat {
    min-height: 32px;
    padding: 4px 12px;
    border: none;
    border-radius: 10px;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
    transition: background-color 120ms ease, color 120ms ease;
}
.dsh-btn-ghost {
    min-height: 30px;
    padding: 4px 10px;
    border: none;
    border-radius: 9px;
    background-color: transparent;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
    transition: background-color 120ms ease, color 120ms ease;
}
.dsh-btn-icon,
.dsh-btn-icon-tonal,
.dsh-prompt-close,
.dsh-toast-close {
    min-width: 32px;
    min-height: 32px;
    padding: 0;
    border: none;
    border-radius: 9px;
    box-shadow: none;
    transition: background-color 120ms ease, color 120ms ease;
}
.dsh-chip,
.dsh-prompt-chip {
    min-height: 28px;
    padding: 2px 10px;
    border-radius: 999px;
    border: none;
    font-size: 12px;
    box-shadow: none;
    transition: background-color 120ms ease;
}
.dsh-chip-action {
    min-height: 28px;
    padding: 2px 11px;
    border-radius: 999px;
    border: none;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
    transition: background-color 120ms ease, color 120ms ease;
}
.dsh-chip-token {
    min-height: 30px;
    padding: 4px 11px;
    border-radius: 9px;
    border: none;
    font-size: 13px;
    font-weight: 400;
    box-shadow: none;
    transition: background-color 100ms ease, color 100ms ease;
}
.dsh-chip-token.is-selected { font-weight: 600; }
.dsh-route-pill {
    min-height: 26px;
    padding: 2px 10px;
    border-radius: 999px;
    border: none;
    font-size: 12px;
    font-weight: 600;
}
.dsh-segmented {
    border: none;
    border-radius: 10px;
    padding: 3px;
}
.dsh-segmented button {
    min-height: 24px;
    padding: 2px 11px;
    border: none;
    border-radius: 7px;
    background-color: transparent;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
}
.dsh-segmented button.is-active { font-weight: 600; }
.dsh-prompt-text {
    border: none;
    border-radius: 12px;
    padding: 10px 12px;
    transition: background-color 120ms ease;
}
.dsh-prompt-input,
.dsh-prompt-input text {
    background-color: transparent;
    font-size: 14px;
}
.dsh-prompt-status { font-size: 12px; }
.dsh-bigbang-preview {
    min-height: 36px;
    padding: 4px 12px;
    border: none;
    border-radius: 10px;
    font-size: 13px;
    transition: background-color 120ms ease;
}
.dsh-toast-card { padding: 11px 13px; border-radius: 16px; }
.dsh-toast-accent { min-width: 4px; border-radius: 999px; }
.dsh-toast-title { font-weight: 600; font-size: 13px; }
.dsh-toast-status { font-size: 12px; }
.dsh-toast-badge {
    padding: 1px 7px;
    border-radius: 999px;
    border: none;
    font-size: 12px;
    font-weight: 600;
}
.dsh-pet-bubble { border-radius: 14px; border: none; box-shadow: none; }
popover.dsh-popover > contents {
    border-radius: 14px;
    padding: 6px;
    border: none;
    box-shadow: none;
}
popover.dsh-popover modelbutton {
    min-height: 32px;
    padding: 4px 12px;
    border-radius: 9px;
    font-size: 13px;
    transition: background-color 100ms ease;
}
popover.dsh-popover separator { margin: 4px 8px; }
.dsh-pet-meme-picker { padding: 6px; }
.dsh-pet-meme-picker button {
    padding: 4px;
    border: none;
    border-radius: 9px;
    transition: background-color 100ms ease;
}
.dsh-find-bar {
    border-radius: 14px;
    padding: 6px 8px;
    margin: 12px 16px 0 0;
}
.dsh-find-entry {
    min-width: 200px;
    min-height: 30px;
    padding: 2px 10px;
    border: none;
    border-radius: 9px;
    font-size: 13px;
    transition: background-color 120ms ease;
}
.dsh-find-count { font-size: 12px; min-width: 44px; }

button.dsh-route-pill {
    background-image: none;
    border: none;
    box-shadow: none;
}
.dsh-settings-page { padding: 26px 32px 36px 32px; }
.dsh-settings-page-head { min-height: 56px; }
.dsh-settings-nav { padding: 18px 12px; min-width: 228px; }
.dsh-settings-brand-row { padding: 2px 10px 14px 10px; }
.dsh-settings-brand { font-size: 16px; font-weight: 700; }
.dsh-settings-version { font-size: 12px; font-variant-numeric: tabular-nums; }
.dsh-settings-nav-group { font-size: 11px; font-weight: 700; padding: 16px 10px 5px 10px; }
.dsh-settings-nav-item {
    min-height: 46px;
    padding: 5px 10px;
    border-radius: 12px;
    font-size: 14px;
    font-weight: 500;
}
.dsh-settings-nav-tile { min-width: 32px; min-height: 32px; border-radius: 10px; }
.dsh-settings-page-icon { min-width: 56px; min-height: 56px; border-radius: 17px; }
.dsh-settings-description { font-size: 13px; }
.dsh-settings-section-head { min-height: 32px; }
.dsh-settings-section-title { font-size: 15px; font-weight: 600; }
.dsh-settings-section-icon { min-width: 32px; min-height: 32px; border-radius: 10px; }
.dsh-settings-row-icon { min-width: 34px; min-height: 34px; border-radius: 10px; }
.dsh-settings-hero { border-radius: 16px; padding: 16px; }
.dsh-settings-preview-stage { border-radius: 14px; padding: 10px; min-height: 160px; min-width: 160px; }
.dsh-settings-stat { font-size: 28px; font-weight: 700; font-variant-numeric: tabular-nums; }
.dsh-settings-preview-caption { font-size: 12px; }
.dsh-quota-hero { border-radius: 14px; padding: 14px; }
.dsh-quota-track { min-height: 10px; border-radius: 999px; }
.dsh-lines-sample { border-radius: 14px; padding: 12px 14px; font-size: 14px; }
.dsh-lines-code {
    border-radius: 12px;
    padding: 12px;
    font-family: monospace;
    font-size: 12px;
}
.dsh-settings-dialog { padding: 20px; }
.dsh-settings-switch-row { min-height: 44px; }
.dsh-settings-row-divider { min-height: 1px; margin: 0; }
.dsh-settings-nav-item.is-active { font-weight: 600; }
.dsh-settings-title { font-size: 24px; font-weight: 700; }
.dsh-settings-heading { font-size: 16px; font-weight: 600; }
.dsh-settings-body { font-size: 14px; font-weight: 500; }
.dsh-settings-muted { font-size: 12px; }
.dsh-settings-path { font-size: 12px; }
.dsh-settings-error,
.dsh-settings-success { font-size: 12px; font-weight: 500; }
.dsh-settings-section { border-radius: 16px; padding: 16px; }
.dsh-settings-error-box { border-radius: 12px; padding: 12px; }
.dsh-settings-icon-button {
    min-width: 44px;
    min-height: 44px;
    padding: 0;
    border-radius: 10px;
}
.dsh-settings-danger {
    min-height: 34px;
    padding: 4px 14px;
    border-radius: 10px;
    font-size: 12px;
    font-weight: 500;
}
.dsh-settings-entry {
    min-height: 34px;
    padding: 4px 10px;
    border-radius: 9px;
    font-size: 13px;
}
.dsh-settings-status-row { min-height: 24px; }
.dsh-settings-actions { min-height: 40px; }
switch.dsh-settings-switch {
    min-width: 40px;
    min-height: 20px;
    padding: 2px;
    border-radius: 999px;
    transition: background-color 140ms ease;
}
switch.dsh-settings-switch > slider {
    min-width: 20px;
    min-height: 20px;
    margin: 0;
    border-radius: 999px;
}
.dsh-settings-window spinbutton {
    min-height: 34px;
    padding: 2px 3px 2px 6px;
    border-radius: 9px;
    font-size: 13px;
    transition: background-color 120ms ease;
}
.dsh-settings-window spinbutton > text {
    min-width: 52px;
    padding: 0 6px;
}
.dsh-settings-window spinbutton > button {
    min-width: 28px;
    min-height: 28px;
    padding: 0;
    border-radius: 7px;
    transition: background-color 120ms ease;
}
.dsh-status-pill {
    min-height: 20px;
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 600;
}
.dsh-settings-flow flowboxchild { padding: 0; margin: 0; }
.dsh-settings-window spinbutton,
.dsh-settings-window scale value { font-variant-numeric: tabular-nums; }
.dsh-choice-card {
    padding: 12px;
    border-radius: 12px;
    min-height: 128px;
    transition: background-color 120ms ease, box-shadow 120ms ease;
}
.dsh-choice-icon {
    min-width: 44px;
    min-height: 44px;
    border-radius: 12px;
}
.dsh-choice-check {
    min-width: 20px;
    min-height: 20px;
    border-radius: 999px;
}
.dsh-choice-title { font-size: 14px; font-weight: 600; }
.dsh-choice-desc { font-size: 12px; }
.dsh-pet-card { min-width: 112px; min-height: 0; padding: 8px; }
.dsh-pet-thumb {
    min-width: 64px;
    min-height: 64px;
    border-radius: 10px;
    padding: 4px;
}
.dsh-pet-card-title { font-size: 12px; font-weight: 600; }
.dsh-empty-state { border-radius: 12px; padding: 12px; }
.dsh-backend-mark {
    min-width: 40px;
    min-height: 40px;
    border-radius: 10px;
}
.dsh-preview-stage {
    min-width: 64px;
    min-height: 48px;
    border-radius: 10px;
    padding: 4px;
}
.dsh-size-preview { border-radius: 999px; }
.dsh-opacity-swatch {
    min-width: 28px;
    min-height: 28px;
    border-radius: 8px;
}
.dsh-settings-expander-label { font-size: 13px; font-weight: 600; }
.dsh-settings-field-label { font-size: 12px; font-weight: 600; }
.dsh-settings-value { font-size: 12px; font-variant-numeric: tabular-nums; }
.dsh-target-menu {
    border-radius: 12px;
    padding: 6px;
    margin-top: 2px;
}
.dsh-target-row {
    min-height: 34px;
    padding: 4px 10px;
    border-radius: 8px;
    font-size: 13px;
    font-weight: 500;
}
.dsh-target-row.is-selected { font-weight: 600; }
.dsh-target-badge {
    padding: 1px 7px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 500;
}
.dsh-target-divider { min-height: 1px; margin: 4px 6px; }
.dsh-target-footer {
    min-height: 32px;
    padding: 4px 10px;
    border-radius: 8px;
    font-size: 12px;
    font-weight: 500;
}
.dsh-target-empty { padding: 8px 10px; }
.dsh-target-note { padding: 4px 10px; }
"#;
    let light = themed_rules(LIGHT);
    let dark = themed_rules(DARK);
    format!("{base}\n{light}\n@media (prefers-color-scheme: dark) {{\n{dark}\n}}\n")
}

thread_local! {
    /// 全应用共享弹窗与浮层设计系统样式表；在同一显示器上只安装一次。
    static SHARED_PROVIDER: OnceCell<gtk4::CssProvider> = const { OnceCell::new() };
}

/// 安装全应用共享的统一弹窗与浮层设计系统样式表（幂等，同一线程只安装一次）。
pub fn install_shared() {
    SHARED_PROVIDER.with(|cell| {
        let _ = cell.get_or_init(|| {
            let provider = gtk4::CssProvider::new();
            provider.load_from_string(&shared_css());
            install(&provider, "shared popup design system");
            provider
        });
    });
}

/// 把样式表挂到默认显示器上，并让它的明暗媒体查询跟随系统偏好。
pub fn install(provider: &gtk4::CssProvider, what: &str) {
    let Some(display) = gtk4::gdk::Display::default() else {
        log::warn!("{what}: no default display; stylesheet not installed");
        return;
    };
    gtk4::style_context_add_provider_for_display(
        &display,
        provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    if !follows_system_color_scheme(provider) {
        log::info!("{what}: the color scheme follows the theme variant");
    }
}

/// 把系统偏好绑到自己的样式表上。GTK 4.20 起每张样式表有自己的明暗属性，媒体查询只认它；GTK 只把
/// 系统偏好绑到主题样式表和用户的 gtk.css 上，应用自己的样式表得自己绑，否则样式表里的
/// `prefers-color-scheme: dark` 永远不成立。更早的 GTK 没有这个属性，媒体查询直接跟随
/// `gtk-application-prefer-dark-theme`，不用绑。返回绑上没有。
fn follows_system_color_scheme(provider: &gtk4::CssProvider) -> bool {
    let Some(settings) = gtk4::Settings::default() else {
        return false;
    };
    if provider.find_property("prefers-color-scheme").is_none() {
        return false;
    }
    settings
        .bind_property(
            "gtk-interface-color-scheme",
            provider,
            "prefers-color-scheme",
        )
        .flags(glib::BindingFlags::SYNC_CREATE)
        .build();
    true
}

#[cfg(test)]
mod tests {
    use super::{shared_css, DARK, LIGHT};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn parse_hex(hex: &str) -> (f64, f64, f64) {
        let h = hex.trim_start_matches('#');
        let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0) as f64 / 255.0;
        let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0) as f64 / 255.0;
        let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0) as f64 / 255.0;
        (r, g, b)
    }

    fn blend(fg: (f64, f64, f64), bg: (f64, f64, f64), alpha: f64) -> (f64, f64, f64) {
        (
            fg.0 * alpha + bg.0 * (1.0 - alpha),
            fg.1 * alpha + bg.1 * (1.0 - alpha),
            fg.2 * alpha + bg.2 * (1.0 - alpha),
        )
    }

    fn rel_luminance((r, g, b): (f64, f64, f64)) -> f64 {
        let lin = |c: f64| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
        let (l1, l2) = (rel_luminance(a), rel_luminance(b));
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn shared_popup_tokens_meet_wcag_aa_contrast_in_both_modes() {
        for (name, t, soft_rgb, soft_alpha) in [
            ("light", LIGHT, parse_hex("#1d4ed8"), 0.10),
            ("dark", DARK, parse_hex("#3b82f6"), 0.18),
        ] {
            let surface = parse_hex(t.surface);
            let subtle = parse_hex(t.surface_subtle);
            let accent = parse_hex(t.accent);
            let accent_hover = parse_hex(t.accent_hover);
            let on_accent = parse_hex(t.on_accent);
            let accent_ink = parse_hex(t.accent_ink);
            let soft_on_surface = blend(soft_rgb, surface, soft_alpha);
            for (pair, ratio) in [
                ("ink/surface", contrast(parse_hex(t.ink), surface)),
                ("ink/subtle", contrast(parse_hex(t.ink), subtle)),
                (
                    "ink_secondary/surface",
                    contrast(parse_hex(t.ink_secondary), surface),
                ),
                ("ink_muted/subtle", contrast(parse_hex(t.ink_muted), subtle)),
                ("on_accent/accent", contrast(on_accent, accent)),
                ("on_accent/accent_hover", contrast(on_accent, accent_hover)),
                (
                    "accent_ink/accent_soft",
                    contrast(accent_ink, soft_on_surface),
                ),
                ("error/surface", contrast(parse_hex(t.error), surface)),
            ] {
                assert!(
                    ratio >= 4.5,
                    "{name} {pair} contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
                );
            }
        }
        for (name, t) in [("light", LIGHT), ("dark", DARK)] {
            let ratio = contrast(parse_hex(t.switch_off), parse_hex(t.surface_subtle));
            assert!(
                ratio >= 3.0,
                "{name} switch_off/surface_subtle contrast {ratio:.2}:1 is below 3:1"
            );
        }
    }

    #[test]
    fn shared_popup_stylesheet_defines_borderless_tonal_surfaces() {
        let css = shared_css();
        for needle in [
            "@media (prefers-color-scheme: dark)",
            "background-image: none;",
            ".dsh-popup-card",
            ".dsh-prompt-card",
            ".dsh-bigbang-card",
            ".dsh-toast-card",
            ".dsh-about-card",
            ".dsh-pet-bubble",
            "popover.dsh-popover > contents",
            ".dsh-find-bar",
            ":focus-visible",
        ] {
            assert!(
                css.contains(needle),
                "missing shared CSS token/rule: {needle}"
            );
        }
        assert!(
            !css.contains("1px solid"),
            "borderless tonal design must not use 1px wireframe outlines"
        );
    }

    #[test]
    fn shared_popup_stylesheet_parses_cleanly_in_gtk4() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let provider = gtk4::CssProvider::new();
            let errors: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
            let capture = Rc::clone(&errors);
            provider.connect_parsing_error(move |_, section, error| {
                capture
                    .borrow_mut()
                    .push(format!("{}: {}", section.to_str(), error.message()));
            });
            provider.load_from_string(&shared_css());
            assert!(
                errors.borrow().is_empty(),
                "GTK4 CSS parse errors: {:?}",
                errors.borrow()
            );
        });
    }
}
