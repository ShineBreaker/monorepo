/* nosd unified GTK base stylesheet — generated from spec/tokens.toml.
   Single visual authority: packages/nosdshell/DESIGN.md */

* {
  -gtk-icon-style: regular;
}

.background {
  color: @window_fg_color;
  background-color: @window_bg_color;
}

.background:backdrop {
  color: @theme_unfocused_fg_color;
  background-color: @theme_unfocused_bg_color;
}

window,
dialog,
messagedialog {
  background-color: @window_bg_color;
  color: @window_fg_color;
}

.view,
textview,
textview text,
iconview {
  color: @view_fg_color;
  background-color: @view_bg_color;
}

textview border {
  background-color: @card_bg_color;
}

.view:selected,
textview text selection,
iconview:selected,
label selection,
entry selection {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
}

.view:disabled,
textview:disabled,
label:disabled {
  color: @disabled_fg_color;
}

.dim-label,
.subtitle {
  color: @on_surface_variant;
}

.monospace {
  font-family: monospace;
}

separator {
  background-color: @separator_color;
  min-width: {{HAIRLINE}}px;
  min-height: {{HAIRLINE}}px;
}

/* ---------------- Typography ---------------- */
.title-1,
.title-2,
.title-3,
.title-4,
.heading {
  font-weight: 600;
}

/* ---------------- Focus Ring (DESIGN §1.11) ---------------- */
button:focus-visible,
entry:focus-visible,
spinbutton:focus-visible,
switch:focus-visible,
check:focus-visible,
radio:focus-visible,
scale:focus-visible,
row:focus-visible,
tab:focus-visible,
modelbutton:focus-visible {
  outline: {{FOCUS_W}}px solid alpha(@accent_bg_color, 0.85);
  outline-offset: {{FOCUS_OFFSET}}px;
}

/* ---------------- Buttons (DESIGN §8.3 pill & flat) ---------------- */
button {
  min-height: {{BTN_INNER_H}}px;
  padding: {{BTN_PAD_V}}px {{PAD_PANEL}}px;
  border: {{CTRL_BORDER}};
  border-radius: {{BUTTON_RADIUS}}px;
  background-color: @strong_color;
  background-image: none;
  box-shadow: none;
  color: @window_fg_color;
  font-weight: 500;
  transition: background-color {{DUR_POINTER}}ms {{CURVE_SWIFT}}, color {{DUR_POINTER}}ms {{CURVE_SWIFT}}, border-color {{DUR_POINTER}}ms {{CURVE_SWIFT}};
}

button:hover {
  background-color: @checked_color;
}

button:active,
button:checked {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
}

button:checked:hover {
  background-color: alpha(@accent_bg_color, 0.90);
}

button:disabled {
  background-color: @idle_color;
  color: @disabled_fg_color;
  border-color: transparent;
}

button:checked:disabled {
  background-color: alpha(@accent_bg_color, 0.38);
  color: alpha(@accent_fg_color, 0.65);
}

button.suggested-action {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
  border-color: transparent;
}

button.suggested-action:hover {
  background-color: alpha(@accent_bg_color, 0.90);
}

button.suggested-action:active,
button.suggested-action:checked {
  background-color: alpha(@accent_bg_color, 0.80);
}

button.suggested-action:disabled {
  background-color: @idle_color;
  color: @disabled_fg_color;
}

button.destructive-action {
  background-color: @destructive_bg_color;
  color: @destructive_fg_color;
  border-color: transparent;
}

button.destructive-action:hover {
  background-color: alpha(@destructive_bg_color, 0.90);
}

button.destructive-action:active,
button.destructive-action:checked {
  background-color: alpha(@destructive_bg_color, 0.80);
}

button.destructive-action:disabled {
  background-color: @idle_color;
  color: @disabled_fg_color;
}

button.flat,
button.image-button.flat,
headerbar button:not(.suggested-action):not(.destructive-action):not(.pill),
toolbar button:not(.suggested-action):not(.destructive-action):not(.pill),
actionbar button:not(.suggested-action):not(.destructive-action):not(.pill) {
  border-radius: {{RADIUS_ROW}}px;
  background-color: transparent;
  padding: {{BTN_FLAT_PAD_V}}px {{GAP_CONTROL}}px;
}

button.flat:hover,
headerbar button:not(.suggested-action):not(.destructive-action):not(.pill):hover,
toolbar button:not(.suggested-action):not(.destructive-action):not(.pill):hover,
actionbar button:not(.suggested-action):not(.destructive-action):not(.pill):hover {
  background-color: @hover_color;
}

button.flat:active,
button.flat:checked,
headerbar button:not(.suggested-action):not(.destructive-action):not(.pill):active,
headerbar button:not(.suggested-action):not(.destructive-action):not(.pill):checked,
toolbar button:not(.suggested-action):not(.destructive-action):not(.pill):active,
toolbar button:not(.suggested-action):not(.destructive-action):not(.pill):checked,
actionbar button:not(.suggested-action):not(.destructive-action):not(.pill):active,
actionbar button:not(.suggested-action):not(.destructive-action):not(.pill):checked {
  background-color: @checked_color;
  color: @window_fg_color;
}

button.flat:disabled {
  background-color: transparent;
  color: @disabled_fg_color;
}

button.pill {
  border-radius: {{BUTTON_RADIUS}}px;
  padding: {{BTN_PAD_V}}px {{GAP_SECTION}}px;
}

button.circular,
button.image-button.circular {
  min-width: {{BASE_WIDGET_SIZE}}px;
  padding: 0;
  border-radius: 50%;
}

button.link {
  background-color: transparent;
  border-color: transparent;
  color: @link_color;
  padding: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
  border-radius: {{RADIUS_ROW}}px;
}

button.link:hover {
  background-color: @hover_color;
}

button.link:visited {
  color: @link_visited_color;
}

.linked > button:not(.combo),
box.linked > button:not(.combo) {
  border-radius: 0;
}

.linked > button:not(.combo):first-child,
box.linked > button:not(.combo):first-child {
  border-top-left-radius: {{BUTTON_RADIUS}}px;
  border-bottom-left-radius: {{BUTTON_RADIUS}}px;
}

.linked > button:not(.combo):last-child,
box.linked > button:not(.combo):last-child {
  border-top-right-radius: {{BUTTON_RADIUS}}px;
  border-bottom-right-radius: {{BUTTON_RADIUS}}px;
}

.linked > button:not(.combo):only-child,
box.linked > button:not(.combo):only-child {
  border-radius: {{BUTTON_RADIUS}}px;
}

.linked.vertical > button:first-child {
  border-radius: {{RADIUS_ITEM}}px {{RADIUS_ITEM}}px 0 0;
}

.linked.vertical > button:last-child {
  border-radius: 0 0 {{RADIUS_ITEM}}px {{RADIUS_ITEM}}px;
}

.linked.vertical > button:only-child {
  border-radius: {{RADIUS_ITEM}}px;
}

/* ---------------- Entries & SpinButtons ---------------- */
entry {
  min-height: {{FIELD_INNER_H}}px;
  padding: 0 {{PAD_CONTROL}}px;
  border: {{CTRL_BORDER}};
  border-radius: {{RADIUS_ITEM}}px;
  background-color: @field_color;
  background-image: none;
  box-shadow: none;
  color: @view_fg_color;
  caret-color: @view_fg_color;
  transition: background-color {{DUR_POINTER}}ms {{CURVE_SWIFT}}, border-color {{DUR_POINTER}}ms {{CURVE_SWIFT}};
}

entry:hover {
  background-color: @strong_color;
}

entry:focus,
entry:focus-within {
  background-color: @field_color;
  border-color: @accent_bg_color;
  box-shadow: {{FOCUS_INSET_SHADOW}};
}

entry:disabled {
  background-color: @idle_color;
  color: @disabled_fg_color;
}

entry.error {
  border-color: @error_bg_color;
  box-shadow: {{ERROR_INSET_SHADOW}};
}

entry.warning {
  border-color: @warning_bg_color;
  box-shadow: {{WARN_INSET_SHADOW}};
}

entry placeholder {
  color: @placeholder_text_color;
}

.linked > entry {
  border-radius: 0;
}

.linked > entry:first-child {
  border-top-left-radius: {{RADIUS_ITEM}}px;
  border-bottom-left-radius: {{RADIUS_ITEM}}px;
}

.linked > entry:last-child {
  border-top-right-radius: {{RADIUS_ITEM}}px;
  border-bottom-right-radius: {{RADIUS_ITEM}}px;
}

.linked > entry:only-child {
  border-radius: {{RADIUS_ITEM}}px;
}

spinbutton:not(.vertical) {
  min-height: {{FIELD_INNER_H}}px;
  padding: 0 {{SPACE1}}px 0 {{PAD_CONTROL}}px;
  border: {{CTRL_BORDER}};
  border-radius: {{RADIUS_ITEM}}px;
  background-color: @field_color;
  color: @view_fg_color;
  transition: background-color {{DUR_POINTER}}ms {{CURVE_SWIFT}}, border-color {{DUR_POINTER}}ms {{CURVE_SWIFT}};
}

spinbutton:not(.vertical):hover {
  background-color: @strong_color;
}

spinbutton:not(.vertical):focus-within {
  background-color: @field_color;
  border-color: @accent_bg_color;
  box-shadow: {{FOCUS_INSET_SHADOW}};
}

spinbutton:not(.vertical):disabled {
  background-color: @idle_color;
  color: @disabled_fg_color;
}

spinbutton:not(.vertical) > button {
  -gtk-icon-style: symbolic;
  min-width: {{HEAD_HEIGHT}}px;
  min-height: {{HEAD_HEIGHT}}px;
  padding: 0;
  margin: {{MICRO}}px;
  border: none;
  border-radius: {{RADIUS_ROW}}px;
  background-color: transparent;
  color: @view_fg_color;
}

spinbutton:not(.vertical) > button:hover {
  background-color: @hover_color;
}

spinbutton:not(.vertical) > button:active {
  background-color: @checked_color;
}

spinbutton:not(.vertical) > button:disabled {
  color: @disabled_fg_color;
  background-color: transparent;
}

spinbutton.vertical {
  border-radius: {{RADIUS_ITEM}}px;
  background-color: @field_color;
  border: {{HAIRLINE}}px solid transparent;
}

spinbutton.vertical > button {
  -gtk-icon-style: symbolic;
  min-width: {{HEAD_HEIGHT}}px;
  min-height: {{HEAD_HEIGHT}}px;
  padding: 0;
  border-radius: {{RADIUS_ROW}}px;
  background-color: transparent;
}

spinbutton.vertical > button:hover {
  background-color: @hover_color;
}

/* ---------------- ComboBox ---------------- */
combobox,
combobox > box {
  margin: 0;
  padding: 0;
  border: none;
  min-height: 0;
}

combobox button.combo {
  min-height: {{FIELD_INNER_H}}px;
  margin: 0;
  padding: 0 {{PAD_CONTROL}}px;
  border: {{CTRL_BORDER}};
  border-radius: {{RADIUS_ITEM}}px;
  background-color: @field_color;
  color: @view_fg_color;
}

combobox button.combo:hover {
  background-color: @strong_color;
}

combobox button.combo:active,
combobox button.combo:checked {
  background-color: @field_color;
  border-color: @accent_bg_color;
  box-shadow: {{FOCUS_INSET_SHADOW}};
  color: @view_fg_color;
}

combobox button.combo:disabled {
  background-color: @idle_color;
  color: @disabled_fg_color;
}

/* ---------------- Switch (40x20, r=10, knob 16) ---------------- */
switch {
  min-width: {{SWITCH_W}}px;
  min-height: {{SWITCH_H}}px;
  padding: 0;
  border: none;
  border-radius: {{SWITCH_RADIUS}}px;
  background-color: @strong_color;
  background-image: none;
  color: transparent;
  transition: background-color {{DUR_SNAP}}ms {{CURVE_SWIFT}};
}

switch:hover {
  background-color: @checked_color;
}

switch:checked {
  background-color: @accent_bg_color;
}

switch:checked:hover {
  background-color: alpha(@accent_bg_color, 0.90);
}

switch:disabled {
  background-color: @idle_color;
}

switch slider {
  min-width: {{SWITCH_KNOB}}px;
  min-height: {{SWITCH_KNOB}}px;
  margin: {{SWITCH_INSET}}px;
  padding: 0;
  border: none;
  border-radius: 50%;
  background-color: @switch_knob_color;
  background-image: none;
  box-shadow: 0 1px 2px @slider_knob_border;
}

switch:disabled slider {
  opacity: 0.38;
}

switch image {
  color: transparent;
  min-width: 0;
  min-height: 0;
}

/* ---------------- Scale (2px groove, 12px white knob) ---------------- */
scale {
  padding: 0;
}

scale.vertical {
  padding: 0;
}

scale trough {
  min-height: {{SLIDER_GROOVE}}px;
  min-width: {{SLIDER_GROOVE}}px;
  margin: 6px 0;
  border: none;
  border-radius: {{RADIUS_MICRO}}px;
  background-color: @strong_color;
  background-image: none;
}

scale.vertical trough {
  min-width: {{SLIDER_GROOVE}}px;
  min-height: 96px;
  margin: 0 6px;
}

scale highlight {
  min-height: {{SLIDER_GROOVE}}px;
  min-width: {{SLIDER_GROOVE}}px;
  border: none;
  border-radius: {{RADIUS_MICRO}}px;
  background-color: @accent_bg_color;
  background-image: none;
}

scale slider {
  min-width: {{SLIDER_KNOB}}px;
  min-height: {{SLIDER_KNOB}}px;
  margin: -5px 0;
  padding: 0;
  border-radius: 50%;
  background-color: @slider_knob_color;
  background-image: none;
  border: {{HAIRLINE}}px solid @slider_knob_border;
  box-shadow: none;
  transition: border-color {{DUR_POINTER}}ms {{CURVE_SWIFT}};
}

scale.vertical slider {
  margin: 0 -5px;
}

scale slider:hover {
  border-color: @accent_bg_color;
}

scale:disabled trough {
  background-color: @idle_color;
}

scale:disabled highlight {
  background-color: alpha(@accent_bg_color, 0.38);
}

scale:disabled slider {
  opacity: 0.38;
}

/* ---------------- ProgressBar & LevelBar (2px) ---------------- */
progressbar trough {
  min-height: {{SLIDER_GROOVE}}px;
  min-width: {{SLIDER_GROOVE}}px;
  border: none;
  border-radius: {{RADIUS_MICRO}}px;
  background-color: @strong_color;
  background-image: none;
}

progressbar progress {
  min-height: {{SLIDER_GROOVE}}px;
  min-width: {{SLIDER_GROOVE}}px;
  border: none;
  border-radius: {{RADIUS_MICRO}}px;
  background-color: @accent_bg_color;
  background-image: none;
}

progressbar.vertical trough,
progressbar.vertical progress {
  min-width: {{SLIDER_GROOVE}}px;
}

headerbar progressbar trough,
.primary-toolbar progressbar trough {
  min-height: {{SLIDER_GROOVE}}px;
}

levelbar trough {
  min-height: {{SPACE1}}px;
  border-radius: {{RADIUS_MICRO}}px;
  background-color: @strong_color;
}

levelbar block {
  min-height: {{SPACE1}}px;
  border-radius: {{RADIUS_MICRO}}px;
}

levelbar block.filled {
  background-color: @accent_bg_color;
}

levelbar block.high {
  background-color: @success_bg_color;
}

levelbar block.low {
  background-color: @warning_bg_color;
}

levelbar block.empty {
  background-color: transparent;
}

/* ---------------- Scrollbar (8px lane, 4px thumb) ---------------- */
scrollbar {
  background-color: transparent;
  border: none;
}

scrollbar trough {
  min-width: {{SCROLL_W}}px;
  min-height: {{SCROLL_W}}px;
  border: none;
  background-color: transparent;
}

scrollbar slider {
  min-width: {{SCROLL_THUMB}}px;
  min-height: 24px;
  margin: {{MICRO}}px;
  border: none;
  border-radius: {{RADIUS_MICRO}}px;
  background-color: @indicator_color;
  transition: background-color {{DUR_POINTER}}ms {{CURVE_SWIFT}};
}

scrollbar.horizontal slider {
  min-width: 24px;
  min-height: {{SCROLL_THUMB}}px;
  margin: {{MICRO}}px;
}

scrollbar slider:hover {
  background-color: @checked_color;
}

scrollbar slider:active {
  background-color: @press_color;
}

scrollbar button {
  min-width: 0;
  min-height: 0;
  padding: 0;
  border: none;
  background: transparent;
}

/* ---------------- HeaderBar / ActionBar / SearchBar ---------------- */
headerbar {
  min-height: 48px;
  padding: 0 {{GAP_CONTROL}}px;
  background-color: @headerbar_bg_color;
  background-image: none;
  color: @headerbar_fg_color;
  border-bottom: {{HAIRLINE}}px solid @borders;
  box-shadow: none;
}

headerbar:backdrop {
  background-color: @headerbar_backdrop_color;
}

headerbar .title {
  font-weight: 600;
  padding: 0 {{GAP_ROW}}px;
}

headerbar .subtitle {
  font-size: smaller;
  color: @on_surface_variant;
}

actionbar {
  background-color: @headerbar_bg_color;
  color: @window_fg_color;
  border-top: {{HAIRLINE}}px solid @borders;
  padding: {{GAP_CONTROL}}px {{PAD_CONTROL}}px;
}

searchbar {
  background-color: @headerbar_bg_color;
  border-bottom: {{HAIRLINE}}px solid @borders;
  padding: {{GAP_CONTROL}}px {{PAD_CONTROL}}px;
}

/* ---------------- Notebooks & Tabs (r=6, 32px tab strip) ---------------- */
notebook > header {
  background-color: @window_bg_color;
  border-color: @borders;
}

notebook > header.top {
  border-bottom: {{HAIRLINE}}px solid @borders;
  padding: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
}

notebook > header.bottom {
  border-top: {{HAIRLINE}}px solid @borders;
  padding: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
}

notebook > header.left {
  border-right: {{HAIRLINE}}px solid @borders;
  padding: {{GAP_CONTROL}}px {{GAP_ATOMIC}}px;
}

notebook > header.right {
  border-left: {{HAIRLINE}}px solid @borders;
  padding: {{GAP_CONTROL}}px {{GAP_ATOMIC}}px;
}

notebook > header tab {
  min-height: {{BASE_WIDGET_SIZE}}px;
  padding: 0 {{PAD_CONTROL}}px;
  margin: {{MICRO}}px;
  border-radius: {{RADIUS_ITEM}}px;
  color: @on_surface_variant;
  background-color: transparent;
  border: {{HAIRLINE}}px solid transparent;
  font-weight: 500;
  transition: background-color {{DUR_POINTER}}ms {{CURVE_SWIFT}}, color {{DUR_POINTER}}ms {{CURVE_SWIFT}};
}

notebook > header tab:hover {
  background-color: @hover_color;
  color: @window_fg_color;
}

notebook > header tab:checked {
  background-color: @strong_color;
  color: @window_fg_color;
}

notebook > stack {
  background-color: @view_bg_color;
}

/* ---------------- Lists, Cards, Trees, Sidebars ---------------- */
frame > border,
.frame {
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_ITEM}}px;
}

.card {
  background-color: @card_bg_color;
  color: @card_fg_color;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_ITEM}}px;
}

list,
listbox {
  background-color: transparent;
  color: @view_fg_color;
}

list.boxed-list,
listbox.boxed-list {
  background-color: @card_bg_color;
  color: @card_fg_color;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_ITEM}}px;
}

list.boxed-list > row,
listbox.boxed-list > row {
  min-height: {{ROW_H}}px;
  border-bottom: {{HAIRLINE}}px solid @separator_color;
  transition: none;
}

list.boxed-list > row:last-child,
listbox.boxed-list > row:last-child {
  border-bottom: none;
}

row {
  min-height: {{ROW_H}}px;
  border-radius: {{RADIUS_ROW}}px;
  transition: none;
}

list.boxed-list > row,
listbox.boxed-list > row {
  border-radius: 0;
}

list.boxed-list > row:first-child,
listbox.boxed-list > row:first-child {
  border-top-left-radius: {{RADIUS_ITEM}}px;
  border-top-right-radius: {{RADIUS_ITEM}}px;
}

list.boxed-list > row:last-child,
listbox.boxed-list > row:last-child {
  border-bottom-left-radius: {{RADIUS_ITEM}}px;
  border-bottom-right-radius: {{RADIUS_ITEM}}px;
}

list.boxed-list > row:only-child,
listbox.boxed-list > row:only-child {
  border-radius: {{RADIUS_ITEM}}px;
}

row.activatable:hover,
list.boxed-list > row.activatable:hover {
  background-color: @subtle_color;
}

row.activatable:active,
list.boxed-list > row.activatable:active {
  background-color: @hover_color;
}

row:selected {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
}

.navigation-sidebar {
  background-color: @sidebar_bg_color;
  color: @sidebar_fg_color;
  padding: {{GAP_CONTROL}}px {{GAP_ATOMIC}}px;
}

.navigation-sidebar > row {
  margin: {{MICRO}}px {{GAP_ATOMIC}}px;
  padding: {{GAP_ATOMIC}}px {{PAD_CONTROL}}px;
  border-radius: {{RADIUS_ROW}}px;
}

.navigation-sidebar > row:hover:not(:selected) {
  background-color: @hover_color;
}

.navigation-sidebar > row:selected {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
}

treeview.view {
  border-left-color: @separator_color;
  border-top-color: @separator_color;
}

treeview.view:hover {
  background-color: @hover_color;
}

treeview.view:selected {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
}

treeview.view header button {
  min-height: {{HEAD_HEIGHT}}px;
  border-radius: 0;
  border: none;
  border-bottom: {{HAIRLINE}}px solid @borders;
  border-right: {{HAIRLINE}}px solid @separator_color;
  background-color: @card_bg_color;
  padding: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
  font-weight: 500;
}

/* ---------------- InfoBars / Tooltips / OSD / Calendar ---------------- */
infobar {
  border-radius: {{RADIUS_ITEM}}px;
  border: {{HAIRLINE}}px solid @borders;
  background-color: @card_bg_color;
  padding: {{GAP_CONTROL}}px {{PAD_CONTROL}}px;
}

infobar.info {
  border-color: @accent_bg_color;
}

infobar.warning {
  border-color: @warning_bg_color;
}

infobar.error {
  border-color: @error_bg_color;
}

tooltip,
tooltip.background {
  background-color: @popover_bg_color;
  color: @popover_fg_color;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_POPUP}}px;
  padding: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
  box-shadow: 0 2px 8px @shadow_color;
}

.osd {
  background-color: @popover_bg_color;
  color: @popover_fg_color;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_WINDOW}}px;
  box-shadow: 0 4px 16px @shadow_color;
}

calendar {
  background-color: @card_bg_color;
  color: @view_fg_color;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_ITEM}}px;
  padding: {{GAP_ATOMIC}}px;
}

calendar:selected {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
  border-radius: {{RADIUS_ROW}}px;
}

calendar.header {
  border-bottom: {{HAIRLINE}}px solid @separator_color;
}

calendar:indeterminate {
  color: @disabled_fg_color;
}

paned > separator {
  min-width: {{HAIRLINE}}px;
  min-height: {{HAIRLINE}}px;
  background-color: @borders;
}

scrolledwindow > overshoot,
scrolledwindow > undershoot {
  background: none;
}
