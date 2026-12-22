import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Compositor
import qs.Services.UI
import qs.Widgets

ColumnLayout {
  id: root
  spacing: 0
  Layout.fillWidth: true

  property var screen

  signal openMainFolderPicker
  signal openMonitorFolderPicker(string monitorName)

  // Section head: this sub-tab used to be an NTabButton (DESIGN §3.5.3)
  // SettingsGroup 1: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true
    NToggle {
      label: I18n.tr("panels.wallpaper.settings-enable-management-label")
      checked: Settings.data.wallpaper.enabled
      onToggled: checked => Settings.data.wallpaper.enabled = checked
      defaultValue: Settings.getDefaultValue("wallpaper.enabled")
    }

    NDccRow {
      visible: Settings.data.wallpaper.enabled
      Layout.fillWidth: true

      NLabel {
        label: I18n.tr("tooltips.wallpaper-selector")
        labelWeight: Style.fontWeightRegular
        Layout.fillWidth: true
      }

      NIconButton {
        icon: "wallpaper-selector"
        tooltipText: I18n.tr("tooltips.wallpaper-selector")
        onClicked: PanelService.getPanel("wallpaperPanel", root.screen)?.toggle()
        Layout.alignment: Qt.AlignVCenter
      }
    }

    NComboBox {
      visible: Settings.data.wallpaper.enabled
      label: I18n.tr("common.position")
      Layout.fillWidth: true
      model: [
        {
          "key": "follow_bar",
          "name": I18n.tr("positions.follow-bar")
        },
        {
          "key": "center",
          "name": I18n.tr("positions.center")
        },
        {
          "key": "top_center",
          "name": I18n.tr("positions.top-center")
        },
        {
          "key": "top_left",
          "name": I18n.tr("positions.top-left")
        },
        {
          "key": "top_right",
          "name": I18n.tr("positions.top-right")
        },
        {
          "key": "bottom_left",
          "name": I18n.tr("positions.bottom-left")
        },
        {
          "key": "bottom_right",
          "name": I18n.tr("positions.bottom-right")
        },
        {
          "key": "bottom_center",
          "name": I18n.tr("positions.bottom-center")
        }
      ]
      currentKey: Settings.data.wallpaper.panelPosition
      onSelected: key => Settings.data.wallpaper.panelPosition = key
      defaultValue: Settings.getDefaultValue("wallpaper.panelPosition")
    }

    NComboBox {
      visible: Settings.data.wallpaper.enabled
      label: I18n.tr("panels.wallpaper.settings-view-mode-label")
      Layout.fillWidth: true
      model: [
        {
          "key": "single",
          "name": I18n.tr("panels.wallpaper.view-mode-single")
        },
        {
          "key": "recursive",
          "name": I18n.tr("panels.wallpaper.view-mode-recursive")
        },
        {
          "key": "browse",
          "name": I18n.tr("panels.wallpaper.view-mode-browse")
        }
      ]
      currentKey: Settings.data.wallpaper.viewMode
      onSelected: key => Settings.data.wallpaper.viewMode = key
      defaultValue: Settings.getDefaultValue("wallpaper.viewMode")
    }

    NTextInputButton {
      id: wallpaperPathInput
      visible: Settings.data.wallpaper.enabled
      label: I18n.tr("panels.wallpaper.settings-folder-label")
      text: Settings.data.wallpaper.directory
      buttonIcon: "folder-open"
      buttonTooltip: I18n.tr("panels.wallpaper.settings-folder-label")
      Layout.fillWidth: true
      onInputTextChanged: text => Settings.data.wallpaper.directory = text
      onButtonClicked: root.openMainFolderPicker()
    }

    NToggle {
      visible: Settings.data.wallpaper.enabled
      label: I18n.tr("panels.wallpaper.settings-monitor-specific-label")
      checked: Settings.data.wallpaper.enableMultiMonitorDirectories
      onToggled: checked => Settings.data.wallpaper.enableMultiMonitorDirectories = checked
      defaultValue: Settings.getDefaultValue("wallpaper.enableMultiMonitorDirectories")
    }

    NBox {
      visible: Settings.data.wallpaper.enabled && Settings.data.wallpaper.enableMultiMonitorDirectories
      Layout.fillWidth: true
      radius: Style.radiusItem
      color: Colors.overlay("field")
      border.color: Colors.borderShell
      border.width: Style.borderS
      implicitHeight: contentCol.implicitHeight + Style.margin2L
      clip: true

      ColumnLayout {
        id: contentCol
        anchors.fill: parent
        anchors.margins: Style.marginL
        spacing: Style.marginM
        Repeater {
          model: Quickshell.screens || []
          delegate: ColumnLayout {
            Layout.fillWidth: true
            spacing: Style.marginS

            NText {
              text: (modelData.name || "Unknown")
              color: Colors.onShell
              font.weight: Style.fontWeightSemiBold
              pointSize: Style.fontSizeM
            }

            NTextInputButton {
              id: monitorDirInput
              text: WallpaperService.getMonitorDirectory(modelData.name)
              buttonIcon: "folder-open"
              buttonTooltip: I18n.tr("panels.wallpaper.settings-monitor-specific-tooltip")
              Layout.fillWidth: true
              onInputEditingFinished: WallpaperService.setMonitorDirectory(modelData.name, monitorDirInput.text)
              onButtonClicked: root.openMonitorFolderPicker(modelData.name)
            }
          }
        }
      }
    }
  }

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
    visible: Settings.data.wallpaper.enabled
  }
  // SettingsGroup 2: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true
    visible: Settings.data.wallpaper.enabled
    NToggle {
      label: I18n.tr("panels.wallpaper.settings-use-original-images-label")
      checked: Settings.data.wallpaper.useOriginalImages
      visible: Settings.data.wallpaper.enabled
      onToggled: checked => Settings.data.wallpaper.useOriginalImages = checked
      defaultValue: Settings.getDefaultValue("wallpaper.useOriginalImages")
    }

    NDccRow {
      Layout.fillWidth: true
      visible: Settings.data.wallpaper.enabled

      NLabel {
        label: I18n.tr("panels.wallpaper.settings-clear-cache-label")
        labelWeight: Style.fontWeightRegular
        Layout.fillWidth: true
      }

      NButton {
        icon: "trash"
        text: I18n.tr("panels.wallpaper.settings-clear-cache-button")
        outlined: true
        onClicked: {
          ImageCacheService.clearLarge();
          ToastService.showNotice(I18n.tr("panels.wallpaper.settings-clear-cache-toast"));
        }
        Layout.alignment: Qt.AlignVCenter
      }
    }
  }

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
    visible: Settings.data.wallpaper.enabled
  }
  // Library display + apply behaviour: one DDE SettingsGroup -- rows stack
  // with the 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true
    visible: Settings.data.wallpaper.enabled
    NToggle {
      label: I18n.tr("panels.wallpaper.settings-show-hidden-files-label")
      checked: Settings.data.wallpaper.showHiddenFiles
      onToggled: checked => Settings.data.wallpaper.showHiddenFiles = checked
      defaultValue: Settings.getDefaultValue("wallpaper.showHiddenFiles")
    }
    NComboBox {
      label: I18n.tr("panels.wallpaper.settings-sort-order-label")
      Layout.fillWidth: true
      model: [
        {
          "key": "name",
          "name": I18n.tr("panels.wallpaper.sort-order-name")
        },
        {
          "key": "name_desc",
          "name": I18n.tr("panels.wallpaper.sort-order-name-desc")
        },
        {
          "key": "date_desc",
          "name": I18n.tr("panels.wallpaper.sort-order-date-desc")
        },
        {
          "key": "date_asc",
          "name": I18n.tr("panels.wallpaper.sort-order-date-asc")
        },
        {
          "key": "random",
          "name": I18n.tr("panels.wallpaper.sort-order-random")
        }
      ]
      currentKey: Settings.data.wallpaper.sortOrder
      onSelected: key => Settings.data.wallpaper.sortOrder = key
      defaultValue: Settings.getDefaultValue("wallpaper.sortOrder")
    }
    NToggle {
      label: I18n.tr("panels.wallpaper.settings-set-all-monitors-label")
      checked: Settings.data.wallpaper.setWallpaperOnAllMonitors
      onToggled: checked => Settings.data.wallpaper.setWallpaperOnAllMonitors = checked
      defaultValue: Settings.getDefaultValue("wallpaper.setWallpaperOnAllMonitors")
    }
    NToggle {
      label: I18n.tr("panels.wallpaper.settings-link-light-dark-label")
      checked: Settings.data.wallpaper.linkLightAndDarkWallpapers
      onToggled: checked => Settings.data.wallpaper.linkLightAndDarkWallpapers = checked
      defaultValue: Settings.getDefaultValue("wallpaper.linkLightAndDarkWallpapers")
    }
  }
  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
    visible: CompositorService.isNiri && Settings.data.wallpaper.enabled
  }
  NSettingsGroup {
    visible: CompositorService.isNiri && Settings.data.wallpaper.enabled
    Layout.fillWidth: true

    NToggle {
      label: I18n.tr("panels.wallpaper.settings-enable-overview-label")
      checked: Settings.data.wallpaper.enabled && Settings.data.wallpaper.overviewEnabled
      onToggled: checked => Settings.data.wallpaper.overviewEnabled = checked
      defaultValue: Settings.getDefaultValue("wallpaper.overviewEnabled")
    }

    NValueSlider {
      Layout.fillWidth: true
      visible: Settings.data.wallpaper.overviewEnabled
      label: I18n.tr("panels.wallpaper.settings-overview-blur-strength-label")
      from: 0.0
      to: 1.0
      stepSize: 0.01
      showReset: true
      value: Settings.data.wallpaper.overviewBlur
      onMoved: value => Settings.data.wallpaper.overviewBlur = value
      text: ((Settings.data.wallpaper.overviewBlur) * 100).toFixed(0) + "%"
      defaultValue: Settings.getDefaultValue("wallpaper.overviewBlur")
    }

    NValueSlider {
      Layout.fillWidth: true
      visible: Settings.data.wallpaper.overviewEnabled
      label: I18n.tr("panels.wallpaper.settings-overview-tint-label")
      from: 0.0
      to: 1.0
      stepSize: 0.01
      showReset: true
      value: Settings.data.wallpaper.overviewTint
      onMoved: value => Settings.data.wallpaper.overviewTint = value
      text: ((Settings.data.wallpaper.overviewTint) * 100).toFixed(0) + "%"
      defaultValue: Settings.getDefaultValue("wallpaper.overviewTint")
    }
  }

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
    visible: Settings.data.wallpaper.enabled
  }

  // Pre-blurred wallpaper for launcher / lock screen / shutdown (DESIGN §4)
  NSettingsGroup {
    Layout.fillWidth: true
    visible: Settings.data.wallpaper.enabled

    NValueSlider {
      Layout.fillWidth: true
      label: I18n.tr("panels.wallpaper.settings-blur-sigma-label")
      from: 0
      to: 80
      stepSize: 1
      showReset: true
      value: Settings.data.wallpaper.blurSigma
      onMoved: value => Settings.data.wallpaper.blurSigma = value
      text: Settings.data.wallpaper.blurSigma > 0 ? Math.round(Settings.data.wallpaper.blurSigma) : I18n.tr("common.auto")
      defaultValue: Settings.getDefaultValue("wallpaper.blurSigma")
    }
  }
}
