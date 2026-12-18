import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.Commons
import qs.Widgets

/**
* NToggle - a DDE SwitchWidget row (DESIGN §3.5.4).
*
* With a label it presents as a SettingsItem row: title on the left, the
* 40x22 DSwitchButton on the right (off = white x 0.2, on = accent, 18 px white
* knob, 150 ms). Without a label — the dock/panel popups — it falls back to the
* bare switch, which is what `dccRow: false` selects.
*/
NDccRow {
  id: root

  property string label: ""
  property string description: ""
  property string icon: ""
  property bool checked: false
  // The row HoverHandler covers the whole row, so it also tracks the switch
  // capsule — one source for hover whether the row or the capsule owns input.
  property bool hovering: root.hovered
  property int baseSize: Math.round(Style.baseWidgetSize * 0.8 * Style.uiScaleRatio)
  property var defaultValue: undefined
  property string settingsPath: ""
  // A labelled toggle is a settings row; a bare one is not.
  property bool dccRow: label !== "" || description !== ""

  signal toggled(bool checked)
  signal entered
  signal exited

  plain: !root.dccRow
  spacing: Style.marginM
  // A labelled toggle is a settings row: DDE's SwitchWidget toggles on a click
  // anywhere in the row, and the hover tint already advertises it. Bare
  // switches (dock/panel popups) keep the click on the capsule itself.
  interactive: root.enabled
  clickable: root.dccRow
  onClicked: root.toggled(!root.checked)
  onHoveringChanged: root.hovering ? root.entered() : root.exited()

  readonly property bool isValueChanged: (defaultValue !== undefined) && (checked !== defaultValue)
  readonly property string indicatorTooltip: defaultValue !== undefined ? I18n.tr("panels.indicator.default-value", {
                                                                                    "value": typeof defaultValue === "boolean" ? (defaultValue ? "true" : "false") : String(defaultValue)
                                                                                  }) : ""

  NLabel {
    id: titleLabel

    Layout.fillWidth: true
    label: root.label
    description: root.description
    icon: root.icon
    labelWeight: Style.fontWeightRegular
    iconColor: root.checked ? Colors.accent : Colors.onShell
    visible: root.label !== "" || root.description !== ""
    showIndicator: root.isValueChanged
    indicatorTooltip: root.indicatorTooltip
    Layout.minimumWidth: root.dccRow ? Math.min(titleLabel.labelImplicitWidth, Style.settingsFieldTitleWidth) : 0
  }

  // DSwitchButton: 40x20 capsule, off = strong(0.20), on = accent, white 16px knob (DESIGN §3.5.4)
  readonly property real _switchBase: Math.round(Style.baseWidgetSize * 0.8 * Style.uiScaleRatio)
  readonly property real _switchScale: _switchBase > 0 ? root.baseSize / _switchBase : 1

  Rectangle {
    id: switcher

    opacity: enabled ? 1.0 : Style.disabledOpacity
    Layout.alignment: Qt.AlignVCenter
    Layout.margins: Style.borderS
    implicitWidth: Math.round(Style.switchWidth * root._switchScale)
    implicitHeight: Math.round(Style.switchHeight * root._switchScale)
    radius: height / 2
    color: root.checked ? Colors.accent : Colors.overlay("strong")

    Behavior on color {
      enabled: !Colors.isTransitioning
      NColorAnim {
        duration: Style.motionSwitch
        curve: "swift"
      }
    }

    Rectangle {
      implicitWidth: Math.round(Style.switchKnob * root._switchScale)
      implicitHeight: Math.round(Style.switchKnob * root._switchScale)
      radius: height / 2
      // DESIGN §3.5.4: the knob is a fixed white disc on both track states
      // (same contract as the slider's knobFill) — onPrimary is dark in
      // dark Material schemes and would turn the disc black.
      color: root.checked ? Colors.knobFill : Colors.onWallpaper
      border.color: Colors.knobBorder
      border.width: Style.borderS
      anchors.verticalCenter: parent.verticalCenter
      anchors.verticalCenterOffset: 0
      x: root.checked ? switcher.width - width - Style.switchKnobInset : Style.switchKnobInset

      Behavior on x {
        NAnim {
          duration: Style.motionSwitch
          curve: "overshoot"
        }
      }
    }

    MouseArea {
      enabled: root.enabled
      anchors.fill: parent
      cursorShape: Qt.PointingHandCursor
      onClicked: {
        if (!enabled)
          return;
        root.toggled(!root.checked);
      }
    }
  }
}
