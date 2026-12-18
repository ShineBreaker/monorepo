/* GTK4 + Libadwaita delta layer — modern CSS, zero legacy GTK3 properties */

/* Check & Radio (16x16 border-box, symbolic recolor background) */
checkbutton > check,
check {
  min-width: {{CHECK_BOX}}px;
  min-height: {{CHECK_BOX}}px;
  margin: 0 {{GAP_ATOMIC}}px 0 0;
  padding: 0;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_ROW}}px;
  background-color: transparent;
}

checkbutton > radio,
radio {
  min-width: {{CHECK_BOX}}px;
  min-height: {{CHECK_BOX}}px;
  margin: 0 {{GAP_ATOMIC}}px 0 0;
  padding: 0;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: 50%;
  background-color: transparent;
}

check:hover,
radio:hover {
  border-color: @accent_bg_color;
  background-color: @idle_color;
}

check:checked {
  background-color: @accent_bg_color;
  border-color: @accent_bg_color;
  color: @accent_fg_color;
  background-image: -gtk-recolor(url("assets/check-symbolic.svg"));
  background-position: center;
  background-repeat: no-repeat;
  background-size: 12px 12px;
}

check:indeterminate,
radio:indeterminate {
  background-color: @accent_bg_color;
  border-color: @accent_bg_color;
  color: @accent_fg_color;
  background-image: -gtk-recolor(url("assets/dash-symbolic.svg"));
  background-position: center;
  background-repeat: no-repeat;
  background-size: 12px 12px;
}

radio:checked {
  background-color: @accent_bg_color;
  border-color: @accent_bg_color;
  color: @accent_fg_color;
  background-image: -gtk-recolor(url("assets/radio-dot-symbolic.svg"));
  background-position: center;
  background-repeat: no-repeat;
  background-size: 12px 12px;
}

check:disabled,
radio:disabled {
  background-color: @idle_color;
  border-color: @separator_color;
  color: @disabled_fg_color;
}

check:checked:disabled,
radio:checked:disabled {
  background-color: alpha(@accent_bg_color, 0.38);
  border-color: transparent;
  color: alpha(@accent_fg_color, 0.65);
}

/* GTK4 Entry & SpinButton inner text node */
entry > text,
spinbutton > text {
  background: transparent;
  border: none;
  padding: 0;
  color: inherit;
}

/* GTK4 DropDown */
dropdown {
  margin: 0;
  padding: 0;
  border: none;
  min-height: 0;
}

dropdown > button {
  min-height: {{FIELD_HEIGHT}}px;
  margin: 0;
  padding: 0 {{PAD_CONTROL}}px;
  border: none;
  border-radius: {{RADIUS_ITEM}}px;
  background-color: @field_color;
  color: @view_fg_color;
  font-weight: 400;
}

dropdown > button > box {
  margin: 0;
  padding: 0;
  min-height: 0;
}

dropdown > button row {
  min-height: 0;
  padding: 0;
}

dropdown > button:hover {
  background-color: @strong_color;
}

dropdown > button:active,
dropdown > button:checked,
dropdown > button:focus-visible {
  background-color: @field_color;
  box-shadow: {{FOCUS_INSET_SHADOW}};
  color: @view_fg_color;
}

dropdown > button:disabled {
  background-color: @idle_color;
  color: @disabled_fg_color;
}

dropdown > popover > contents {
  border-radius: {{RADIUS_POPUP}}px;
  padding: {{GAP_ATOMIC}}px;
}

/* GTK4 Popovers & Menus */
popover > contents {
  background-color: @popover_bg_color;
  color: @popover_fg_color;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_POPUP}}px;
  padding: {{GAP_ATOMIC}}px;
  box-shadow: 0 2px 8px @shadow_color;
}

popover.menu > contents {
  padding: {{GAP_ATOMIC}}px;
}

popover.menu modelbutton,
popover modelbutton.flat {
  min-height: {{HEAD_HEIGHT}}px;
  padding: {{GAP_ATOMIC}}px {{PAD_CONTROL}}px;
  border-radius: {{RADIUS_ROW}}px;
  background-color: transparent;
  color: @popover_fg_color;
  transition: none;
}

popover.menu modelbutton:hover,
popover modelbutton.flat:hover,
popover.menu modelbutton:selected,
popover modelbutton.flat:selected {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
}

popover.menu modelbutton:disabled {
  color: @disabled_fg_color;
}

popover.menu separator {
  margin: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
}

/* GTK4 ListView / ColumnView */
listview,
columnview {
  background-color: @view_bg_color;
  color: @view_fg_color;
}

listview > row,
columnview > listview > row {
  min-height: {{ROW_H}}px;
  padding: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
  border-radius: {{RADIUS_ROW}}px;
  transition: none;
}

listview > row:hover:not(:selected),
columnview > listview > row:hover:not(:selected) {
  background-color: @hover_color;
}

listview > row:selected,
columnview > listview > row:selected {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
}

columnview > header > button {
  min-height: {{HEAD_HEIGHT}}px;
  border-radius: 0;
  border: none;
  border-bottom: {{HAIRLINE}}px solid @borders;
  border-right: {{HAIRLINE}}px solid @separator_color;
  background-color: @card_bg_color;
  padding: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
}

/* GTK4 CSD Window & WindowControls (never clobber headerbar menubutton) */
window.csd {
  border-radius: {{RADIUS_WINDOW}}px;
  border: {{HAIRLINE}}px solid @borders;
  box-shadow: 0 8px 28px @shadow_color, 0 2px 8px @shadow_color;
}

window.csd.maximized,
window.csd.fullscreen,
window.csd.tiled {
  border-radius: 0;
  border: none;
  box-shadow: none;
}

headerbar windowcontrols > button {
  min-width: {{HEAD_HEIGHT}}px;
  min-height: {{HEAD_HEIGHT}}px;
  padding: 0;
  margin: 0 {{MICRO}}px;
  border-radius: 50%;
  background-color: transparent;
  color: @headerbar_fg_color;
}

headerbar windowcontrols > button:hover {
  background-color: @hover_color;
}

headerbar windowcontrols > button.close:hover {
  background-color: @destructive_bg_color;
  color: @destructive_fg_color;
}

headerbar windowcontrols > button.close:active {
  background-color: alpha(@destructive_bg_color, 0.80);
  color: @destructive_fg_color;
}

/* ---------------- Libadwaita 1.4-1.7 Widgets ---------------- */
window.csd > contents > clamp,
preferencespage > scrolledwindow > viewport > clamp {
  padding: {{GAP_SECTION}}px {{PAD_PANEL}}px;
}

preferencesgroup > box > box > label.heading {
  font-weight: 600;
  margin-bottom: {{GAP_CONTROL}}px;
}

row.action,
row.expander,
row.switch,
row.combo,
row.entry,
row.spin {
  min-height: {{ROW_H}}px;
  padding: {{GAP_ATOMIC}}px {{PAD_PANEL}}px;
}

row.entry > box.header > text,
row.spin > box.header > text {
  background: transparent;
}

banner {
  background-color: @card_bg_color;
  color: @card_fg_color;
  border-bottom: {{HAIRLINE}}px solid @borders;
  padding: {{GAP_CONTROL}}px {{PAD_PANEL}}px;
}

toast {
  background-color: @popover_bg_color;
  color: @popover_fg_color;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_POPUP}}px;
  padding: {{GAP_CONTROL}}px {{PAD_PANEL}}px;
  margin: {{GAP_GROUP}}px;
  box-shadow: 0 2px 8px @shadow_color;
}

alertdialog,
dialog.message {
  border-radius: {{RADIUS_WINDOW}}px;
  background-color: @dialog_bg_color;
  color: @dialog_fg_color;
}

statuspage > scrolledwindow > viewport > box {
  padding: {{GAP_MODULE}}px {{PAD_DIALOG}}px;
}

tabbar > revealer > box {
  background-color: @headerbar_bg_color;
  border-bottom: {{HAIRLINE}}px solid @borders;
  padding: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
}

tabbar tab {
  min-height: {{BASE_WIDGET_SIZE}}px;
  border-radius: {{RADIUS_ITEM}}px;
  padding: 0 {{PAD_CONTROL}}px;
  background-color: transparent;
  color: @on_surface_variant;
}

tabbar tab:hover {
  background-color: @hover_color;
  color: @window_fg_color;
}

tabbar tab:selected {
  background-color: @strong_color;
  color: @window_fg_color;
}

overlay-split-view > .sidebar-pane,
navigation-split-view > .sidebar-pane {
  background-color: @sidebar_bg_color;
  color: @sidebar_fg_color;
  border-right: {{HAIRLINE}}px solid @borders;
}
