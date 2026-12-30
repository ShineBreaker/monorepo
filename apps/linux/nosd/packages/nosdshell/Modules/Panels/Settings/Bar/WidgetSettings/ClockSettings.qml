import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.Commons
import qs.Services.System
import qs.Widgets

ColumnLayout {
  id: root
  spacing: Style.marginM
  width: Style.settingsWidgetContentWidth

  // Properties to receive data from parent
  property var screen: null
  property var widgetData: null
  property var widgetMetadata: null

  signal settingsChanged(var settings)

  WidgetSettingsHelper {
    id: settingsHelper
    widgetData: root.widgetData
    widgetMetadata: root.widgetMetadata
  }

  readonly property var fontsState: NosdCore.topic("fonts.state").data

  ListModel {
    id: availableFontsModel
  }

  function fontOptions(items) {
    const result = [{
      "key": Qt.application.font.family,
      "name": I18n.tr("panels.indicator.system-default")
    }];
    for (let i = 0; i < (items ? items.length : 0); i++) {
      result.push({
        "key": items[i].key,
        "name": items[i].name
      });
    }
    return result;
  }

  function syncFonts() {
    const available = root.fontOptions(root.fontsState.available);
    availableFontsModel.clear();
    for (let i = 0; i < available.length; i++)
      availableFontsModel.append(available[i]);
  }

  Timer {
    id: fontsSyncTimer
    interval: 0
    repeat: false
    onTriggered: root.syncFonts()
  }

  Connections {
    target: I18n
    function onTranslationsLoaded() {
      fontsSyncTimer.restart();
    }
  }

  Component.onCompleted: fontsSyncTimer.restart()

  Connections {
    target: NosdCore.topic("fonts.state")
    function onRevChanged() {
      fontsSyncTimer.restart();
    }
    function onReadyChanged() {
      fontsSyncTimer.restart();
    }
  }

  NosdSubscription {
    topics: ["fonts.state"]
    active: root.visible
  }

  // Local state
  property string valueClockColor: settingsHelper.value("clockColor")
  property bool valueUseCustomFont: settingsHelper.value("useCustomFont")
  property string valueCustomFont: settingsHelper.value("customFont")
  property string valueFormatHorizontal: settingsHelper.value("formatHorizontal")
  property string valueFormatVertical: settingsHelper.value("formatVertical")
  property string valueTooltipFormat: settingsHelper.value("tooltipFormat")
  property int valueLineSpacing: settingsHelper.value("lineSpacing")

  readonly property color textColor: Colors.resolveColorKey(valueClockColor)

  // Track the currently focused input field
  property var focusedInput: null
  property int focusedLineIndex: -1

  readonly property var now: Time.now

  function saveSettings() {
    var settings = settingsHelper.save();
    settingsChanged(settings);
    return settings;
  }

  // Function to insert token at cursor position in the focused input
  function insertToken(token) {
    if (!focusedInput || !focusedInput.inputItem) {
      // If no input is focused, default to horiz
      if (inputHoriz.inputItem) {
        inputHoriz.inputItem.focus = true;
        focusedInput = inputHoriz;
      }
    }

    if (focusedInput && focusedInput.inputItem) {
      var input = focusedInput.inputItem;
      var cursorPos = input.cursorPosition;
      var currentText = input.text;

      // Insert token at cursor position
      var newText = currentText.substring(0, cursorPos) + token + currentText.substring(cursorPos);
      input.text = newText + " ";

      // Move cursor after the inserted token
      input.cursorPosition = cursorPos + token.length + 1;

      // Ensure the input keeps focus
      input.focus = true;
    }
  }

  NColorChoice {
    label: I18n.tr("common.select-text-color")
    currentKey: valueClockColor
    onSelected: key => {
      settingsHelper.set("clockColor", key);
      saveSettings();
    }
    defaultValue: widgetMetadata.clockColor
  }

  NToggle {
    Layout.fillWidth: true
    label: I18n.tr("bar.clock.use-custom-font-label")
    checked: valueUseCustomFont
    onToggled: checked => {
      settingsHelper.set("useCustomFont", checked);
      saveSettings();
    }
    defaultValue: widgetMetadata.useCustomFont
  }

  NSearchableComboBox {
    Layout.fillWidth: true
    visible: valueUseCustomFont
    label: I18n.tr("bar.clock.custom-font-label")
    model: availableFontsModel
    currentKey: valueCustomFont
    placeholder: I18n.tr("bar.clock.custom-font-placeholder")
    searchPlaceholder: I18n.tr("bar.clock.custom-font-search-placeholder")
    popupHeight: 420
    minimumWidth: Style.settingsPopupFieldWidthWide
    onSelected: function (key) {
      settingsHelper.set("customFont", key);
      saveSettings();
    }
    defaultValue: Settings.data.ui.fontDefault
  }

  NDivider {
    Layout.fillWidth: true
  }

  NHeader {
    label: I18n.tr("bar.clock.clock-display-label")
  }

  RowLayout {
    id: main

    spacing: Style.marginL
    Layout.fillWidth: true
    Layout.alignment: Qt.AlignHCenter | Qt.AlignTop

    ColumnLayout {
      spacing: Style.marginM

      Layout.fillWidth: true
      Layout.preferredWidth: 1 // Equal sizing hint
      Layout.alignment: Qt.AlignHCenter | Qt.AlignTop

      NTextInput {
        id: inputHoriz
        Layout.fillWidth: true
        label: I18n.tr("bar.clock.horizontal-bar-label")
        placeholderText: "HH:mm ddd, MMM dd"
        text: valueFormatHorizontal
        onTextChanged: {
          settingsHelper.set("formatHorizontal", text);
          saveSettings();
        }
        Component.onCompleted: {
          if (inputItem) {
            inputItem.onActiveFocusChanged.connect(function () {
              if (inputItem.activeFocus) {
                root.focusedInput = inputHoriz;
              }
            });
          }
        }
        defaultValue: widgetMetadata.formatHorizontal
      }

      Item {
        Layout.fillHeight: true
      }

      NTextInput {
        id: inputVert
        Layout.fillWidth: true
        label: I18n.tr("bar.clock.vertical-bar-label")
        // Tokens are Qt format tokens and must not be localized
        placeholderText: "HH mm dd MM"
        text: valueFormatVertical
        onTextChanged: {
          settingsHelper.set("formatVertical", text);
          saveSettings();
        }
        Component.onCompleted: {
          if (inputItem) {
            inputItem.onActiveFocusChanged.connect(function () {
              if (inputItem.activeFocus) {
                root.focusedInput = inputVert;
              }
            });
          }
        }
        defaultValue: widgetMetadata.formatVertical
      }

      NTextInput {
        id: inputTooltip
        Layout.fillWidth: true
        label: I18n.tr("bar.clock.tooltip-format-label")
        placeholderText: "HH:mm, ddd MMM dd"
        text: valueTooltipFormat
        onTextChanged: {
          settingsHelper.set("tooltipFormat", text);
          saveSettings();
        }
        Component.onCompleted: {
          if (inputItem) {
            inputItem.onActiveFocusChanged.connect(function () {
              if (inputItem.activeFocus) {
                root.focusedInput = inputTooltip;
              }
            });
          }
        }
        defaultValue: widgetMetadata.tooltipFormat
      }

      NSpinBox {
        Layout.fillWidth: true
        label: I18n.tr("bar.clock.line-spacing-label")
        from: -10
        to: 20
        value: valueLineSpacing
        onValueChanged: {
          settingsHelper.set("lineSpacing", value);
          saveSettings();
        }
        defaultValue: widgetMetadata.lineSpacing
      }
    }

    // --------------
    // Preview
    ColumnLayout {
      Layout.alignment: Qt.AlignHCenter | Qt.AlignTop
      Layout.fillWidth: false

      NLabel {
        label: I18n.tr("bar.clock.preview")
        Layout.alignment: Qt.AlignHCenter | Qt.AlignTop
      }

      Rectangle {
        Layout.preferredWidth: Style.clockPreviewWidth
        Layout.preferredHeight: Style.clockPreviewHeight // Fixed height instead of fillHeight

        color: Colors.overlay("field")
        radius: Style.radiusItem
        border.color: Colors.accent
        border.width: Style.borderS

        ColumnLayout {
          spacing: Style.marginM
          anchors.centerIn: parent

          ColumnLayout {
            spacing: -2 // nosd:raw-ok optical tightening between stacked vertical clock lines
            Layout.alignment: Qt.AlignHCenter

            // Horizontal
            Repeater {
              Layout.topMargin: Style.marginM
              model: I18n.locale.toString(now, valueFormatHorizontal.trim()).split("\\n")
              delegate: NText {
                visible: text !== ""
                text: modelData
                family: valueUseCustomFont && valueCustomFont ? valueCustomFont : Settings.data.ui.fontDefault
                pointSize: Style.fontSizeM
                font.weight: Style.fontWeightSemiBold
                color: textColor
                wrapMode: Text.WordWrap
                Layout.alignment: Qt.AlignHCenter | Qt.AlignVCenter

                Behavior on color {
                  enabled: !Colors.isTransitioning
                  NColorAnim {
                    duration: Style.motionSwitch
                    curve: "swift"
                  }
                }
              }
            }
          }

          NDivider {
            Layout.fillWidth: true
          }

          // Vertical
          ColumnLayout {
            spacing: -2 // nosd:raw-ok optical tightening between stacked vertical clock lines
            Layout.alignment: Qt.AlignHCenter

            Repeater {
              Layout.topMargin: Style.marginM
              model: I18n.locale.toString(now, valueFormatVertical.trim()).split(" ")
              delegate: NText {
                visible: text !== ""
                text: modelData
                family: valueUseCustomFont && valueCustomFont ? valueCustomFont : Settings.data.ui.fontDefault
                pointSize: Style.fontSizeM
                font.weight: Style.fontWeightSemiBold
                color: textColor
                wrapMode: Text.WordWrap
                Layout.alignment: Qt.AlignHCenter | Qt.AlignVCenter

                Behavior on color {
                  enabled: !Colors.isTransitioning
                  NColorAnim {
                    duration: Style.motionSwitch
                    curve: "swift"
                  }
                }
              }
            }
          }
        }
      }
    }
  }

  NDivider {
    Layout.topMargin: Style.marginM
    Layout.bottomMargin: Style.marginM
  }

  NDateTimeTokens {
    Layout.fillWidth: true
    Layout.preferredHeight: Style.dateTokenPickerHeight

    // Connect to token clicked signal if NDateTimeTokens provides it
    onTokenClicked: token => root.insertToken(token)
  }
}
