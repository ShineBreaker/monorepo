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

  property bool valueShowBackground: settingsHelper.value("showBackground")
  property bool valueRoundedCorners: settingsHelper.value("roundedCorners")
  property string valueClockStyle: settingsHelper.value("clockStyle")
  property string valueClockColor: settingsHelper.value("clockColor")
  property bool valueUseCustomFont: settingsHelper.value("useCustomFont")
  property string valueCustomFont: settingsHelper.value("customFont")
  property string valueFormat: settingsHelper.value("format")

  // Track the currently focused input field
  property var focusedInput: null

  readonly property bool isMinimalMode: valueClockStyle === "minimal"
  readonly property var now: Time.now

  function saveSettings() {
    var settings = settingsHelper.save();
    settingsChanged(settings);
    return settings;
  }

  // Function to insert token at cursor position in the focused input
  function insertToken(token) {
    if (!focusedInput || !focusedInput.inputItem) {
      // If no input is focused, default to format input
      if (formatInput.inputItem) {
        formatInput.inputItem.focus = true;
        focusedInput = formatInput;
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
      saveSettings();
    }
  }

  NComboBox {
    Layout.fillWidth: true
    label: I18n.tr("panels.desktop-widgets.clock-style-label")
    currentKey: valueClockStyle
    minimumWidth: 260 * Style.uiScaleRatio
    model: [
      {
        "key": "minimal",
        "name": I18n.tr("panels.desktop-widgets.clock-style-minimal")
      },
      {
        "key": "digital",
        "name": I18n.tr("panels.desktop-widgets.clock-style-digital")
      },
      {
        "key": "analog",
        "name": I18n.tr("panels.desktop-widgets.clock-style-analog")
      },
      {
        "key": "binary",
        "name": I18n.tr("panels.desktop-widgets.clock-style-binary")
      }
    ]
    onSelected: key => {
      settingsHelper.set("clockStyle", key);
      saveSettings();
    }
    defaultValue: widgetMetadata.clockStyle
  }

  NColorChoice {
    label: I18n.tr("common.select-color")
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
    enabled: valueClockStyle === "minimal"
    defaultValue: Settings.data.ui.fontDefault
  }

  NDivider {
    Layout.fillWidth: true
    visible: isMinimalMode
  }

  NHeader {
    visible: isMinimalMode
    label: I18n.tr("bar.clock.clock-display-label")
  }

  // Format editor - only visible in minimal mode
  RowLayout {
    id: main
    visible: isMinimalMode
    spacing: Style.marginL
    Layout.fillWidth: true
    Layout.alignment: Qt.AlignHCenter | Qt.AlignTop

    ColumnLayout {
      spacing: Style.marginM
      Layout.fillWidth: true
      Layout.preferredWidth: 1
      Layout.alignment: Qt.AlignHCenter | Qt.AlignTop

      NTextInput {
        id: formatInput
        Layout.fillWidth: true
        label: I18n.tr("panels.desktop-widgets.clock-format-label")
        placeholderText: "HH:mm\\nd MMMM yyyy"
        text: valueFormat
        onTextChanged: {
          settingsHelper.set("format", text);
          settingsChanged(saveSettings());
        }
        Component.onCompleted: {
          if (inputItem) {
            inputItem.onActiveFocusChanged.connect(function () {
              if (inputItem.activeFocus) {
                root.focusedInput = formatInput;
              }
            });
          }
        }
        defaultValue: widgetMetadata.format
      }
    }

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
        Layout.preferredHeight: Style.clockPreviewHeight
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

            Repeater {
              Layout.topMargin: Style.marginM
              model: I18n.locale.toString(now, valueFormat.trim()).split("\\n")
              delegate: NText {
                visible: text !== ""
                text: modelData
                family: valueUseCustomFont && valueCustomFont ? valueCustomFont : Settings.data.ui.fontDefault
                pointSize: Style.fontSizeM
                font.weight: Style.fontWeightSemiBold
                color: Colors.resolveColorKey(valueClockColor)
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
    visible: isMinimalMode
  }

  NDateTimeTokens {
    Layout.fillWidth: true
    height: Style.dateTokenPickerHeightCompact
    visible: isMinimalMode
    onTokenClicked: token => root.insertToken(token)
  }

  NDivider {
    Layout.fillWidth: true
  }

  NToggle {
    Layout.fillWidth: true
    label: I18n.tr("panels.desktop-widgets.clock-show-background-label")
    checked: valueShowBackground
    onToggled: checked => {
      settingsHelper.set("showBackground", checked);
      saveSettings();
    }
    defaultValue: widgetMetadata.showBackground
  }

  NToggle {
    Layout.fillWidth: true
    visible: valueShowBackground
    label: I18n.tr("panels.desktop-widgets.clock-rounded-corners-label")
    checked: valueRoundedCorners
    onToggled: checked => {
      settingsHelper.set("roundedCorners", checked);
      saveSettings();
    }
    defaultValue: widgetMetadata.roundedCorners
  }
}
