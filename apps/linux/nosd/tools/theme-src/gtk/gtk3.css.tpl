/* GTK3 delta layer — border-box compensation, menus, titlebar, legacy check/radio */

/* Button / Check / Radio GTK3 box-sizing adjustments */
.check,
check,
treeview.check {
  min-width: {{CHECK_INNER}}px;
  min-height: {{CHECK_INNER}}px;
  margin: 0 {{GAP_ATOMIC}}px 0 0;
  padding: 0;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_ROW}}px;
  background-color: transparent;
  -gtk-icon-source: none;
}

.radio,
radio,
treeview.radio {
  min-width: {{CHECK_INNER}}px;
  min-height: {{CHECK_INNER}}px;
  margin: 0 {{GAP_ATOMIC}}px 0 0;
  padding: 0;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: 50%;
  background-color: transparent;
  -gtk-icon-source: none;
}

check:hover,
radio:hover {
  border-color: @accent_bg_color;
  background-color: @idle_color;
}

check:checked,
.check:checked,
treeview.check:checked {
  background-color: @accent_bg_color;
  border-color: @accent_bg_color;
  color: @accent_fg_color;
  -gtk-icon-source: -gtk-recolor(url("assets/check-symbolic.svg"));
}

check:indeterminate,
.check:indeterminate,
treeview.check:indeterminate,
radio:indeterminate,
.radio:indeterminate,
treeview.radio:indeterminate {
  background-color: @accent_bg_color;
  border-color: @accent_bg_color;
  color: @accent_fg_color;
  -gtk-icon-source: -gtk-recolor(url("assets/dash-symbolic.svg"));
}

radio:checked,
.radio:checked,
treeview.radio:checked {
  background-color: @accent_bg_color;
  border-color: @accent_bg_color;
  color: @accent_fg_color;
  -gtk-icon-source: -gtk-recolor(url("assets/radio-dot-symbolic.svg"));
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

button:focus {
  outline: {{FOCUS_W}}px solid alpha(@accent_bg_color, 0.85);
  outline-offset: {{FOCUS_OFFSET}}px;
  -gtk-outline-radius: 50%;
}

/* GTK3 Menus & Popovers (r=8 popup, pad=4, r=4 menuitem, 0ms hover) */
menubar,
.menubar {
  background-color: @headerbar_bg_color;
  color: @headerbar_fg_color;
  border-bottom: {{HAIRLINE}}px solid @borders;
  padding: {{MICRO}}px {{GAP_ATOMIC}}px;
}

menubar > menuitem,
.menubar > menuitem {
  min-height: {{HEAD_HEIGHT}}px;
  padding: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
  border-radius: {{RADIUS_ROW}}px;
  transition: none;
}

menubar > menuitem:hover {
  background-color: @hover_color;
}

menu,
.menu,
.context-menu {
  padding: {{GAP_ATOMIC}}px;
  background-color: @popover_bg_color;
  color: @popover_fg_color;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_POPUP}}px;
}

menu menuitem,
.menu menuitem,
.context-menu menuitem {
  min-height: {{HEAD_HEIGHT}}px;
  padding: {{GAP_ATOMIC}}px {{PAD_CONTROL}}px;
  border-radius: {{RADIUS_ROW}}px;
  transition: none;
}

menu menuitem:hover,
.menu menuitem:hover,
.context-menu menuitem:hover {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
}

menu menuitem:disabled,
.menu menuitem:disabled {
  color: @disabled_fg_color;
}

menu separator,
.menu separator {
  margin: {{GAP_ATOMIC}}px {{GAP_CONTROL}}px;
}

popover.background {
  background-color: @popover_bg_color;
  color: @popover_fg_color;
  border: {{HAIRLINE}}px solid @borders;
  border-radius: {{RADIUS_POPUP}}px;
  padding: {{GAP_ATOMIC}}px;
  box-shadow: 0 2px 8px @shadow_color;
}

popover.background.menu modelbutton,
popover.background modelbutton.flat {
  min-height: {{HEAD_HEIGHT}}px;
  padding: {{GAP_ATOMIC}}px {{PAD_CONTROL}}px;
  border-radius: {{RADIUS_ROW}}px;
  transition: none;
}

popover.background.menu modelbutton:hover,
popover.background modelbutton.flat:hover {
  background-color: @accent_bg_color;
  color: @accent_fg_color;
}

/* GTK3 SpinButton inner entry stays clean inside bordered container */
spinbutton:not(.vertical) > entry {
  min-height: 0;
  padding: 0 {{GAP_ATOMIC}}px 0 0;
  border: none;
  background-color: transparent;
}

/* GTK3 CSD Window Decorations & Titlebuttons */
decoration {
  border-radius: {{RADIUS_WINDOW}}px {{RADIUS_WINDOW}}px 0 0;
  border: {{HAIRLINE}}px solid @borders;
  box-shadow: 0 8px 28px @shadow_color, 0 2px 8px @shadow_color;
}

window.maximized decoration,
window.fullscreen decoration,
window.tiled decoration {
  border-radius: 0;
  box-shadow: none;
}

headerbar button.titlebutton {
  min-width: {{HEAD_HEIGHT}}px;
  min-height: {{HEAD_HEIGHT}}px;
  padding: 0;
  margin: 0 {{MICRO}}px;
  border-radius: 50%;
  background-color: transparent;
  color: @headerbar_fg_color;
}

headerbar button.titlebutton:hover {
  background-color: @hover_color;
}

headerbar button.titlebutton.close:hover {
  background-color: @destructive_bg_color;
  color: @destructive_fg_color;
}

headerbar button.titlebutton.close:active {
  background-color: alpha(@destructive_bg_color, 0.80);
  color: @destructive_fg_color;
}
