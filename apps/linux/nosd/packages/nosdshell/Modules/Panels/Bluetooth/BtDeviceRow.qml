import Nosd.Core 1.0
import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Services.Networking
import qs.Widgets

// One device row for all three Bluetooth lists in the panel — connected, paired
// and available (DESIGN §3.2 弹出层列表): the whole row is the primary action
// (connect an open device, disconnect a connected one) and the trailing controls
// are secondary, surfacing only on the hovered row. The list already marks a
// connected device with the accent check and its status line, so a permanent
// column of disconnect / forget / details buttons on every row would only repeat
// that. The three sections differ solely in which entries they hold, so they
// share this component instead of each Repeater growing its own copy of the row.
Rectangle {
  id: root

  // ListView 角色属性：委托随 ListModel 增量更新，不再按索引读取 JS 数组。
  required property string key
  required property string address
  required property string displayName
  required property string deviceIcon
  required property bool connected
  // Pairing or (dis)connecting: the row shows an in-row spinner and stops
  // taking taps while the adapter works on the device.
  required property bool busy
  required property bool pairing
  required property bool disconnecting
  required property bool paired
  required property bool trusted

  readonly property var entry: ({
                                  "key": root.key,
                                  "address": root.address,
                                  "displayName": root.displayName,
                                  "deviceIcon": root.deviceIcon,
                                  "connected": root.connected,
                                  "busy": root.busy,
                                  "pairing": root.pairing,
                                  "disconnecting": root.disconnecting,
                                  "paired": root.paired,
                                  "trusted": root.trusted
                                })

  // Only a device we already paired or trusted can be forgotten.
  readonly property bool known: root.paired || root.trusted

  radius: Style.radiusRow
  color: rowHover.hovered ? Colors.overlay("hover") : "transparent"

  HoverHandler {
    id: rowHover
  }

  // Secondary actions live here so they never shift the name when they appear.
  RowLayout {
    anchors.fill: parent
    anchors.leftMargin: Style.marginM
    anchors.rightMargin: Style.marginS
    spacing: Style.marginS

    NIcon {
      icon: root.entry?.deviceIcon || "bt-device-generic"
      pointSize: Style.fontSizeXL
      color: Colors.onShell
      visible: icon !== ""
    }

    NText {
      Layout.fillWidth: true
      text: BluetoothUi.displayName(root.entry)
      pointSize: Style.fontSizeM
      elide: Text.ElideRight
    }

    // Status of the row's primary action, in words — the accent check alone
    // only says "connected", not "still working on it".
    NText {
      visible: root.connected || root.busy
      text: {
        if (root.pairing)
          return I18n.tr("common.pairing");
        if (root.disconnecting)
          return I18n.tr("common.disconnecting");
        if (root.busy)
          return I18n.tr("common.connecting");
        return I18n.tr("common.connected");
      }
      pointSize: Style.fontSizeS
      color: Colors.onShellSecondary
    }

    NIcon {
      visible: root.connected && !root.busy
      icon: "check"
      pointSize: Style.fontSizeXL
      color: Colors.accent
    }

    NBusyIndicator {
      visible: root.busy
      running: root.busy
      size: Style.fontSizeM
    }

    // Secondary actions (DESIGN §3.2): only on the hovered row.
    NIconButton {
      visible: rowHover.hovered && root.connected
      icon: "bluetooth-off"
      colorFg: Colors.onShell
      tooltipText: I18n.tr("common.disconnect")
      onClicked: root.disconnectRequested(root.entry)
    }

    NIconButton {
      visible: rowHover.hovered && root.known
      icon: "info-circle"
      colorFg: Colors.onShell
      onClicked: root.detailsRequested(root.entry)
    }

    NIconButton {
      visible: rowHover.hovered && root.known && !root.connected && !root.busy
      icon: "trash"
      colorFg: Colors.onShell
      onClicked: {
        if (root.entry?.address) {
          NosdCore.call("bluetooth.forget", {
            address: root.entry.address
          });
        }
      }
    }
  }

  // The row itself is the primary action. A TapHandler rather than a MouseArea
  // so the row-end buttons above still take their own clicks.
  TapHandler {
    enabled: root.entry !== undefined && !root.busy
    acceptedButtons: Qt.LeftButton
    cursorShape: Qt.PointingHandCursor
    onTapped: {
      if (root.connected) {
        root.disconnectRequested(root.entry);
      } else if (root.entry?.address) {
        NosdCore.call("bluetooth.connect", {
          address: root.entry.address
        });
      }
    }
  }

  signal disconnectRequested(var device)
  signal detailsRequested(var device)
}
