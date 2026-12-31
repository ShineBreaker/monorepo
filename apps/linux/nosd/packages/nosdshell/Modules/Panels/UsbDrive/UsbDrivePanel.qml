import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Modules.MainScreen
import qs.Services.Hardware
import qs.Services.UI
import qs.Widgets

SmartPanel {
  id: root

  dimsBackground: false

  preferredWidth: Math.round(320 * Style.uiScaleRatio)

  panelContent: Item {
    id: panelContent

    property real contentPreferredHeight: Math.min(mainLayout.implicitHeight + Style.margin2M, (root.screen?.height ?? 1080) * 0.7)

    readonly property var storageData: NosdCore.topic("hardware.storage").data
    readonly property int storageRev: NosdCore.topic("hardware.storage").rev
    readonly property var storageModel: NosdCore.listModel("hardware.storage")
    readonly property var devices: {
      const rev = panelContent.storageRev;
      if (rev < 0)
        return [];
      const rows = [];
      for (let i = 0; i < panelContent.storageModel.count; ++i) {
        const row = panelContent.storageModel.get(i);
        if (row)
          rows.push(row);
      }
      return rows;
    }
    readonly property int totalDevices: panelContent.devices.length
    readonly property int mountedCount: panelContent.devices.filter(device => device && device.mounted === true).length
    readonly property bool busy: panelContent.storageData.busy === true
    readonly property bool available: panelContent.storageData.available === true

    NosdSubscription {
      topics: ["hardware.storage"]
      active: true
    }

    function runAction(method, args, failureKey) {
      NosdCore.call(method, args, function (ok, result, error) {
        if (!ok) {
          Logger.w("UsbDrive", method + " failed: " + (error || "unknown"));
          ToastService.showError(I18n.tr(failureKey), String(error || ""));
        }
      });
    }

    function deviceTarget(device) {
      return device ? (device.key || device.device || device.path || "") : "";
    }

    function unmountAll() {
      for (let i = 0; i < panelContent.devices.length; ++i) {
        const device = panelContent.devices[i];
        if (device && device.mounted === true) {
          panelContent.runAction("storage.unmount", {
            "path": panelContent.deviceTarget(device)
          }, "usb-drive.unmount-failed");
        }
      }
    }

    function ejectAll() {
      const seen = ({});
      for (let i = 0; i < panelContent.devices.length; ++i) {
        const device = panelContent.devices[i];
        if (!device)
          continue;
        const drive = device.drivePath || panelContent.deviceTarget(device);
        if (!drive || seen[drive])
          continue;
        seen[drive] = true;
        panelContent.runAction("storage.eject", {
          "path": drive
        }, "usb-drive.eject-failed");
      }
    }

    NScrollView {
      id: scrollView
      anchors.fill: parent
      horizontalPolicy: ScrollBar.AlwaysOff
      verticalPolicy: ScrollBar.AsNeeded
      reserveScrollbarSpace: false

      ColumnLayout {
        id: mainLayout
        width: scrollView.availableWidth
        spacing: Style.marginS

        Item {
          Layout.fillWidth: true
          Layout.preferredHeight: Style.quickPanelRowHeight
          Layout.topMargin: Style.marginS

          RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Style.marginM
            anchors.rightMargin: Style.marginM
            spacing: Style.marginS

            NIcon {
              icon: "usb"
              pointSize: Style.fontSizeXL
              color: Colors.accent
            }

            NText {
              Layout.fillWidth: true
              text: I18n.tr("widgets.label-usb-drive")
              pointSize: Style.fontSizeM
              font.weight: Font.DemiBold
              elide: Text.ElideRight
            }

            NIconButton {
              icon: "refresh"
              baseSize: Style.baseWidgetSize * 0.8
              enabled: !panelContent.busy
              tooltipText: I18n.tr("common.refresh")
              colorBg: "transparent"
              colorFg: Colors.onShellSecondary
              colorBgHover: Colors.overlay("hover")
              colorFgHover: Colors.onShell
              colorBorder: "transparent"
              colorBorderHover: "transparent"
              onClicked: NosdCore.call("storage.refresh", {})
            }
          }
        }

        NText {
          Layout.fillWidth: true
          Layout.leftMargin: Style.marginM
          Layout.rightMargin: Style.marginM
          visible: panelContent.totalDevices === 0
          text: panelContent.available ? I18n.tr("usb-drive.empty") : I18n.tr("usb-drive.unavailable")
          pointSize: Style.fontSizeM
          color: Colors.onShellSecondary
          horizontalAlignment: Text.AlignHCenter
          wrapMode: Text.WordWrap
        }

        ListView {
          id: deviceList
          visible: panelContent.totalDevices > 0
          Layout.fillWidth: true
          Layout.leftMargin: Style.marginM
          Layout.rightMargin: Style.marginM
          Layout.preferredHeight: contentHeight
          clip: true
          interactive: false
          boundsBehavior: Flickable.StopAtBounds
          spacing: Style.marginS
          model: panelContent.storageModel

          delegate: Rectangle {
            id: deviceRow
            required property string key
            required property string path
            required property string device
            required property string label
            required property string fsType
            required property string connectionBus
            required property string drivePath
            required property string mountPoint
            required property bool mounted
            required property real sizeBytes
            required property real usedBytes
            required property real availableBytes
            required property real usedPercent
            readonly property string displayLabel: label || device || key || ""
            readonly property var deviceInfo: ({
                                                 "key": key,
                                                 "path": path,
                                                 "device": device,
                                                 "drivePath": drivePath
                                               })
            width: deviceList.width
            height: deviceContent.implicitHeight + Style.marginS * 2
            radius: Style.radiusRow
            color: deviceHover.hovered ? Colors.overlay("hover") : "transparent"

            HoverHandler {
              id: deviceHover
            }

            ColumnLayout {
              id: deviceContent
              anchors.left: parent.left
              anchors.right: parent.right
              anchors.top: parent.top
              anchors.margins: Style.marginS
              spacing: Style.marginXS

              RowLayout {
                Layout.fillWidth: true
                spacing: Style.marginS

                NIcon {
                  icon: "usb"
                  pointSize: Style.fontSizeL
                  color: deviceRow.mounted ? Colors.accent : Colors.onShellSecondary
                }

                ColumnLayout {
                  Layout.fillWidth: true
                  spacing: 0

                  NText {
                    Layout.fillWidth: true
                    text: deviceRow.displayLabel
                    pointSize: Style.fontSizeM
                    font.weight: Style.fontWeightMedium
                    color: Colors.onShell
                    elide: Text.ElideRight
                  }

                  NText {
                    Layout.fillWidth: true
                    text: {
                      const parts = [];
                      if (deviceRow.sizeBytes > 0)
                        parts.push(HardwareUi.formatBytes(deviceRow.sizeBytes));
                      if (deviceRow.fsType)
                        parts.push(String(deviceRow.fsType).toUpperCase());
                      if (deviceRow.connectionBus)
                        parts.push(String(deviceRow.connectionBus).toUpperCase());
                      return parts.join(" · ");
                    }
                    pointSize: Style.fontSizeXS
                    color: Colors.onShellSecondary
                    elide: Text.ElideRight
                  }
                }

                NIconButton {
                  visible: deviceRow.mounted === true
                  icon: "folder-open"
                  baseSize: Style.baseWidgetSize * 0.8
                  tooltipText: I18n.tr("common.open")
                  colorBg: "transparent"
                  colorFg: Colors.onShellSecondary
                  colorBgHover: Colors.overlay("hover")
                  colorFgHover: Colors.onShell
                  colorBorder: "transparent"
                  colorBorderHover: "transparent"
                  onClicked: {
                    const mountPoint = deviceRow.mountPoint || "";
                    if (mountPoint !== "")
                      Quickshell.execDetached(["xdg-open", mountPoint]);
                  }
                }

                NIconButton {
                  icon: deviceRow.mounted === true ? "plug-connected-x" : "plug-connected"
                  baseSize: Style.baseWidgetSize * 0.8
                  enabled: !panelContent.busy
                  tooltipText: deviceRow.mounted === true ? I18n.tr("usb-drive.unmount") : I18n.tr("usb-drive.mount")
                  colorBg: "transparent"
                  colorFg: Colors.onShellSecondary
                  colorBgHover: Colors.overlay("hover")
                  colorFgHover: Colors.onShell
                  colorBorder: "transparent"
                  colorBorderHover: "transparent"
                  onClicked: {
                    const target = panelContent.deviceTarget(deviceRow.deviceInfo);
                    if (!target)
                      return;
                    const mounted = deviceRow.mounted === true;
                    panelContent.runAction(mounted ? "storage.unmount" : "storage.mount", {
                                             "path": target
                                           }, mounted ? "usb-drive.unmount-failed" : "usb-drive.mount-failed");
                  }
                }

                NIconButton {
                  icon: "player-eject"
                  baseSize: Style.baseWidgetSize * 0.8
                  enabled: !panelContent.busy
                  tooltipText: I18n.tr("usb-drive.eject")
                  colorBg: "transparent"
                  colorFg: Colors.onShellSecondary
                  colorBgHover: Colors.overlay("hover")
                  colorFgHover: Colors.onShell
                  colorBorder: "transparent"
                  colorBorderHover: "transparent"
                  onClicked: {
                    const target = deviceRow.drivePath || panelContent.deviceTarget(deviceRow.deviceInfo);
                    if (!target)
                      return;
                    panelContent.runAction("storage.eject", {
                                             "path": target
                                           }, "usb-drive.eject-failed");
                  }
                }
              }

              NLinearGauge {
                visible: deviceRow.mounted === true
                Layout.fillWidth: true
                Layout.preferredHeight: Style.progressTrackHeight
                orientation: Qt.Horizontal
                ratio: Math.max(0, Math.min(1, Number(deviceRow.usedPercent || 0) / 100))
                fillColor: Colors.accent
              }

              NText {
                visible: deviceRow.mounted === true
                Layout.fillWidth: true
                text: {
                  return I18n.tr("usb-drive.used", {
                                   "size": HardwareUi.formatBytes(deviceRow.usedBytes || 0)
                                 }) + " · " + I18n.tr("usb-drive.free", {
                                                        "size": HardwareUi.formatBytes(deviceRow.availableBytes || 0)
                  });
                }
                pointSize: Style.fontSizeXS
                color: Colors.onShellTertiary
                elide: Text.ElideRight
              }
            }
          }
        }

        NText {
          Layout.fillWidth: true
          Layout.leftMargin: Style.marginM
          Layout.rightMargin: Style.marginM
          visible: String(panelContent.storageData.lastError || "") !== ""
          text: String(panelContent.storageData.lastError || "")
          pointSize: Style.fontSizeXS
          color: Colors.mError
          wrapMode: Text.WordWrap
        }

        RowLayout {
          Layout.fillWidth: true
          Layout.leftMargin: Style.marginM
          Layout.rightMargin: Style.marginM
          Layout.topMargin: Style.marginXS
          Layout.bottomMargin: Style.marginM
          spacing: Style.marginS
          visible: panelContent.totalDevices > 0

          NButton {
            Layout.fillWidth: true
            text: I18n.tr("usb-drive.unmount-all")
            enabled: panelContent.mountedCount > 0 && !panelContent.busy
            onClicked: panelContent.unmountAll()
          }

          NButton {
            Layout.fillWidth: true
            text: I18n.tr("usb-drive.eject-all")
            enabled: !panelContent.busy
            onClicked: panelContent.ejectAll()
          }
        }
      }
    }
  }
}
