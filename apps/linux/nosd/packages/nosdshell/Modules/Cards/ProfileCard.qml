import Nosd.Core 1.0
import QtQuick
import QtQuick.Effects
import QtQuick.Layouts
import Quickshell
import Quickshell.Widgets
import qs.Commons
import qs.Services.Hardware
import qs.Services.System
import qs.Services.UI
import qs.Widgets

// Header card with avatar, user and quick actions
NBox {
  id: root

  readonly property var hostInfo: NosdCore.topic("hardware.host").data
  property double nowMs: Date.now()
  readonly property string uptimeText: Time.formatVagueHumanReadableDuration(HardwareUi.hostUptimeSeconds(root.hostInfo, root.nowMs))

  Timer {
    interval: 60000
    repeat: true
    running: root.visible
    onTriggered: root.nowMs = Date.now()
  }

  RowLayout {
    anchors.left: parent.left
    anchors.right: parent.right
    anchors.top: parent.top
    anchors.bottom: parent.bottom
    anchors.margins: Style.marginM
    spacing: Style.marginM

    NImageRounded {
      Layout.preferredWidth: Math.round(Style.baseWidgetSize * 1.25 * Style.uiScaleRatio)
      Layout.preferredHeight: Math.round(Style.baseWidgetSize * 1.25 * Style.uiScaleRatio)
      radius: Layout.preferredWidth / 2
      imagePath: Settings.preprocessPath(Settings.data.general.avatarImage)
      sourceSize: {
        const px = Math.ceil(Math.round(Style.baseWidgetSize * 1.25 * Style.uiScaleRatio) * (Screen.devicePixelRatio || 1));
        return Qt.size(px, px);
      }
      fallbackImagePath: Settings.ddeDefaultAvatar
      fallbackIcon: "person"
      borderColor: Colors.mPrimary
      borderWidth: Style.borderS * 1.5
    }

    ColumnLayout {
      Layout.fillWidth: true
      Layout.minimumWidth: 0
      spacing: Style.marginXXS
      NText {
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        text: HardwareUi.hostDisplayName(root.hostInfo)
        font.weight: Style.fontWeightBold
      }
      NText {
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        text: I18n.tr("system.uptime", {
                        "uptime": uptimeText
                      })
        pointSize: Style.fontSizeS
        color: Colors.mOnSurfaceVariant
      }
    }

    RowLayout {
      spacing: Style.marginS
      Layout.fillWidth: false
      Layout.alignment: Qt.AlignRight | Qt.AlignVCenter
      Item {
        Layout.fillWidth: true
      }
      NIconButton {
        icon: "settings"
        tooltipText: I18n.tr("tooltips.open-settings")
        onClicked: {
          // Better close the control center in case the settings open in a separate window
          PanelService.openedPanel?.close();

          SettingsPanelService.openHome(screen);
        }
      }

      NIconButton {
        icon: "power"
        tooltipText: I18n.tr("tooltips.session-menu")
        onClicked: {
          PanelService.getPanel("sessionMenuPanel", screen)?.open();
          PanelService.getPanel("controlCenterPanel", screen)?.close();
        }
      }

      NIconButton {
        icon: "close"
        tooltipText: I18n.tr("common.close")
        onClicked: {
          PanelService.getPanel("controlCenterPanel", screen)?.close();
        }
      }
    }
  }

  function updateSystemInfo() {
    root.nowMs = Date.now();
  }
}
