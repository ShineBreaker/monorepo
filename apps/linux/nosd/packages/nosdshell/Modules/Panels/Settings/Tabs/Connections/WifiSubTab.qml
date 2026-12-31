import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell

import qs.Commons
import qs.Services.Networking
import qs.Services.System
import qs.Services.UI
import qs.Widgets

Item {
  id: root
  Layout.fillWidth: true
  implicitHeight: mainLayout.implicitHeight

  // Configuration for shared use (e.g. by NetworkPanel)
  property bool showOnlyLists: false
  // DDE dock-applet mode (NetworkPanel): transparent rows, no card chrome
  property bool flat: false

  // State properties
  property string passwordSsid: ""
  property string identity: ""
  property string enterpriseEap: "peap"
  property string enterprisePhase2: "mschapv2"
  property string enterpriseAnonIdentity: ""
  property string enterpriseCaCert: ""
  property string expandedSsid: ""
  property string infoSsid: ""
  property int ipVersion: 4
  property bool detailsGrid: (Settings.data && Settings.data.network && Settings.data.network.wifiDetailsViewMode === "grid")

  readonly property var networkState: NosdCore.topic("network.state").data
  readonly property var bluetoothState: NosdCore.topic("bluetooth.state").data
  readonly property bool bluetoothAvailable: root.bluetoothState.available === true
  readonly property bool wifiEnabled: root.networkState.wifiEnabled === true
  readonly property bool wifiAvailable: root.networkState.wifiAvailable === true
  readonly property bool airplaneModeEnabled: root.networkState.airplaneModeEnabled === true
  readonly property bool ethernetAvailable: root.networkState.ethernetAvailable === true
  readonly property bool connecting: root.networkState.connecting === true
  readonly property string connectingTo: root.networkState.connectingTo || ""
  readonly property string disconnectingFrom: root.networkState.disconnectingFrom || ""
  readonly property string forgettingNetwork: root.networkState.forgettingNetwork || ""
  readonly property string connectivity: root.networkState.connectivity || "unknown"
  readonly property var activeWifiDetails: root.networkState.activeWifiDetails ?? ({})
  readonly property string activeWifiIf: root.networkState.activeWifiIf || ""
  readonly property var wifiModel: NosdCore.listModel("network.wifi")
  readonly property int wifiRev: NosdCore.topic("network.wifi").rev
  readonly property int availableCount: {
    const rev = root.wifiRev;
    if (rev < 0) {
      return 0;
    }
    let count = 0;
    for (let i = 0; i < root.wifiModel.count; ++i) {
      const row = root.wifiModel.get(i);
      if (row && !row.connected && !row.existing) {
        count++;
      }
    }
    return count;
  }

  readonly property var sysstat: NosdCore.topic("sysstat").data
  readonly property real rxSpeed: root.sysstat.rxSpeed || 0
  readonly property real txSpeed: root.sysstat.txSpeed || 0

  NosdSubscription {
    topics: ["network.state", "network.wifi", "bluetooth.state", "sysstat"]
    active: root.effectivelyVisible
  }

  // Combined visibility check: tab must be visible AND the window must be visible
  readonly property bool effectivelyVisible: root.visible && Window.window && Window.window.visible

  // Settings lists: the group head is a row INSIDE the block (NDccHead), so
  // the outer column adds no gap of its own. The dock popup (flat) keeps a
  // section gap between its label and the rows.
  readonly property int listHeadSpacing: root.flat ? Style.marginM : 0

  onEffectivelyVisibleChanged: {
    if (effectivelyVisible && root.wifiEnabled && !showOnlyLists) {
      NosdCore.call("network.refresh_details", {
        kind: "wifi"
      });
    }
  }

  // Actions
  function requestPassword(ssid) {
    passwordSsid = ssid;
    identity = "";
    enterpriseEap = "peap";
    enterprisePhase2 = "mschapv2";
    enterpriseAnonIdentity = "";
    enterpriseCaCert = "";
    expandedSsid = "";
  }
  function connectNetwork(ssid, password, hidden, security, identity, enterpriseConfig) {
    NosdCore.call("network.connect", {
      ssid: ssid,
      password: password || "",
      hidden: hidden === true,
      security: security || "",
      identity: identity || "",
      enterprise: enterpriseConfig || ({})
    });
  }
  function submitPassword(ssid, password, identity = "") {
    const row = root.wifiModel.getByKey(ssid);
    root.connectNetwork(ssid, password, false, (row && row.security) || "", identity, {
      eap: enterpriseEap,
      phase2: enterprisePhase2,
      anonIdentity: enterpriseAnonIdentity,
      caCert: enterpriseCaCert
    });
    passwordSsid = "";
  }
  function cancelPassword() {
    passwordSsid = "";
  }
  function requestForget(ssid) {
    expandedSsid = (expandedSsid === ssid) ? "" : ssid;
  }
  function confirmForget(ssid) {
    NosdCore.call("network.forget", {
      ssid: ssid
    });
    expandedSsid = "";
  }
  function refreshWifiDetails() {
    NosdCore.call("network.refresh_details", {
      kind: "wifi"
    });
  }
  function sectionLabel(section) {
    switch (section) {
    case "connected":
      return I18n.tr("common.connected");
    case "saved":
      return I18n.tr("wifi.panel.known-networks");
    default:
      return I18n.tr("wifi.panel.available-networks");
    }
  }
  function cancelForget() {
    expandedSsid = "";
  }

  ColumnLayout {
    id: mainLayout
    anchors.left: parent.left
    anchors.right: parent.right
    spacing: root.showOnlyLists ? Style.marginM : Style.settingsGroupSpacing

    // Master toggle — a DDE SettingsGroup of one row (§3.5.4); the caption
    // under it is the row's own description.
    NToggle {
      visible: !root.showOnlyLists
      Layout.fillWidth: true
      label: I18n.tr("common.wifi")
      icon: root.wifiEnabled ? "wifi" : "wifi-off"
      checked: root.wifiEnabled
      enabled: !root.airplaneModeEnabled && root.wifiAvailable
      onToggled: checked => NosdCore.call("network.set_wifi_enabled", {
                                                     enabled: checked
                                                   })
    }

    // Wi-Fi list: virtualized ListView bound directly to the daemon's hot cache.
    ListView {
      id: wifiListView
      visible: root.wifiEnabled && root.wifiModel.count > 0
      Layout.fillWidth: true
      Layout.preferredHeight: contentHeight
      clip: true
      interactive: false
      boundsBehavior: Flickable.StopAtBounds
      spacing: root.flat ? Style.marginM : Style.settingsGroupGap
      model: root.wifiModel
      section.property: "group"

      section.delegate: Component {
        Item {
          id: sectionHead
          required property string section
          width: wifiListView.width
          implicitHeight: root.flat ? flatHead.height : groupHead.height
          height: implicitHeight

          NLabel {
            id: flatHead
            visible: root.flat
            label: root.sectionLabel(sectionHead.section)
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: Style.marginS
            height: implicitHeight
          }

          NDccHead {
            id: groupHead
            visible: !root.flat
            label: root.sectionLabel(sectionHead.section)
            anchors.left: parent.left
            anchors.right: parent.right
            height: implicitHeight
          }
        }
      }

      delegate: nboxDelegate
    }

    // Add hidden network — a clickable row at the tail of the available group.
    NDccRow {
      visible: !root.showOnlyLists && root.wifiEnabled && root.availableCount > 0
      Layout.fillWidth: true
      clickable: true
      onClicked: {
        addNetworkPopup.customSsid = "";
        addNetworkPopup.customPassword = "";
        addNetworkPopup.customSecurityKey = "wpa2-psk";
        addNetworkPopup.open();
      }

      NIcon {
        icon: "plus"
        pointSize: Style.fontSizeXXL
        color: Colors.onShellTertiary
      }

      NText {
        text: I18n.tr("wifi.panel.add-network")
        pointSize: Style.fontSizeM
        color: Colors.onShell
        Layout.fillWidth: true
      }
    }

    // Airplane Mode
    NToggle {
      visible: !root.showOnlyLists && root.wifiAvailable && root.bluetoothAvailable
      Layout.fillWidth: true
      label: I18n.tr("toast.airplane-mode.title")
      icon: root.airplaneModeEnabled ? "plane" : "plane-off"
      checked: root.airplaneModeEnabled
      onToggled: checked => NosdCore.call("network.set_airplane_mode", {
                                                     enabled: checked
                                                   })
    }

    // Ethernet details layout — the same card lives in the network popup
    // panel (DESIGN §3.2); this row exposes the persisted view mode here
    // because the settings tree has no dedicated Ethernet page.
    NSettingsGroup {
      visible: !root.showOnlyLists && root.ethernetAvailable
      Layout.fillWidth: true
      title: I18n.tr("common.ethernet")

      NComboBox {
        Layout.fillWidth: true
        label: I18n.tr("panels.connections.ethernet-details-view-label")
        model: [
          {
            "key": "grid",
            "name": I18n.tr("options.launcher-view-mode.grid")
          },
          {
            "key": "list",
            "name": I18n.tr("options.launcher-view-mode.list")
          }
        ]
        currentKey: Settings.data.network.ethernetDetailsViewMode
        onSelected: function (key) {
          Settings.data.network.ethernetDetailsViewMode = key;
        }
        defaultValue: Settings.getDefaultValue("network.ethernetDetailsViewMode")
      }
    }
  }

  // Add Hidden Network Popup
  Popup {
    id: addNetworkPopup
    visible: false
    enter: NPopupEnter {}
    exit: NPopupExit {}
    anchors.centerIn: parent
    width: Math.min(parent.width * 0.9, 400 * Style.uiScaleRatio)
    height: addNetworkContent.implicitHeight + Style.margin2L
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onAboutToShow: PanelService.hostSettingsPopup(addNetworkPopup, null)

    property string customSsid: ""
    property string customPassword: ""
    property string customIdentity: ""
    property string customSecurityKey: "wpa2-psk"
    property string customEnterpriseEap: "peap"
    property string customEnterprisePhase2: "mschapv2"
    property string customEnterpriseAnonIdentity: ""
    property string customEnterpriseCaCert: ""
    property bool customShowPassword: false
    property bool customIsHidden: false

    onOpened: {
      customSsidInput.inputItem.forceActiveFocus();
    }

    // Make background transparent so we can use NDropShadow
    background: Item {}

    // Shadow effect (behind background)
    NDropShadow {
      anchors.fill: customPopupBg
      source: customPopupBg
      autoPaddingEnabled: true
      z: -1
    }

    Rectangle {
      id: customPopupBg
      anchors.fill: parent
      radius: Style.radiusWindow
      color: Colors.maskShell
      border.color: Colors.borderShell
      border.width: Style.borderS
    }

    ColumnLayout {
      id: addNetworkContent
      anchors.centerIn: parent
      width: parent.width - (Style.marginL * 2)
      spacing: Style.marginM

      // Header with Icon
      RowLayout {
        Layout.fillWidth: true
        spacing: Style.marginM

        NImageRounded {
          Layout.preferredWidth: Style.fontSizeXXL * 2
          Layout.preferredHeight: Style.fontSizeXXL * 2
          fallbackIcon: "wifi"
          borderWidth: 0
        }

        ColumnLayout {
          Layout.fillWidth: true
          spacing: Style.marginXS

          NText {
            text: I18n.tr("wifi.panel.add-network")
            pointSize: Style.fontSizeL
            font.weight: Style.fontWeightSemiBold
            color: Colors.onShell
            wrapMode: Text.Wrap
            Layout.fillWidth: true
          }
        }
      }

      // Input Fields
      NTextInput {
        id: customSsidInput
        Layout.fillWidth: true
        inputIconName: "wifi"
        placeholderText: I18n.tr("wifi.panel.network-name-ssid")
        label: I18n.tr("wifi.panel.network-name-ssid")
        text: addNetworkPopup.customSsid
        onTextChanged: addNetworkPopup.customSsid = text
        onEditingFinished: {
          if (addNetworkPopup.customSsid.length > 0 && (addNetworkPopup.customSecurityKey === "open" || addNetworkPopup.customPassword.length > 0)) {
            NosdCore.call("network.connect", {
              ssid: addNetworkPopup.customSsid,
              password: addNetworkPopup.customPassword,
              hidden: addNetworkPopup.customIsHidden,
              security: addNetworkPopup.customSecurityKey,
              identity: addNetworkPopup.customIdentity,
              enterprise: {
                eap: addNetworkPopup.customEnterpriseEap,
                phase2: addNetworkPopup.customEnterprisePhase2,
                anonIdentity: addNetworkPopup.customEnterpriseAnonIdentity,
                caCert: addNetworkPopup.customEnterpriseCaCert
              }
            });
            addNetworkPopup.close();
          }
        }
      }

      NComboBox {
        Layout.fillWidth: true
        model: NetworkUi.supportedSecurityTypes
        currentKey: addNetworkPopup.customSecurityKey
        onSelected: key => {
          addNetworkPopup.customSecurityKey = key;
        }
      }

      ColumnLayout {
        visible: addNetworkPopup.customSecurityKey.indexOf("-eap") !== -1
        Layout.fillWidth: true
        spacing: Style.marginM

        NComboBox {
          Layout.fillWidth: true
          label: I18n.tr("wifi.enterprise.eap-method")
          model: [
            {
              key: "peap",
              name: "PEAP"
            },
            {
              key: "ttls",
              name: "TTLS"
            }
          ]
          currentKey: addNetworkPopup.customEnterpriseEap
          onSelected: key => addNetworkPopup.customEnterpriseEap = key
        }

        NComboBox {
          Layout.fillWidth: true
          label: I18n.tr("wifi.enterprise.phase2-auth")
          model: [
            {
              key: "mschapv2",
              name: "MSCHAPv2"
            },
            {
              key: "pap",
              name: "PAP"
            },
            {
              key: "mschap",
              name: "MSCHAP"
            },
            {
              key: "chap",
              name: "CHAP"
            }
          ]
          currentKey: addNetworkPopup.customEnterprisePhase2
          onSelected: key => addNetworkPopup.customEnterprisePhase2 = key
        }
      }

      NTextInput {
        id: customAnonIdentityInput
        Layout.fillWidth: true
        inputIconName: "user-question"
        visible: addNetworkPopup.customSecurityKey.indexOf("-eap") !== -1
        placeholderText: I18n.tr("wifi.enterprise.anonymous-identity")
        label: I18n.tr("wifi.enterprise.anonymous-identity")
        text: addNetworkPopup.customEnterpriseAnonIdentity
        onTextChanged: addNetworkPopup.customEnterpriseAnonIdentity = text
      }

      RowLayout {
        Layout.fillWidth: true
        spacing: Style.marginM
        visible: addNetworkPopup.customSecurityKey.indexOf("-eap") !== -1

        NTextInput {
          id: customCaCertInput
          Layout.fillWidth: true
          inputIconName: "certificate"
          placeholderText: I18n.tr("wifi.enterprise.ca-cert")
          label: I18n.tr("wifi.enterprise.ca-cert")
          text: addNetworkPopup.customEnterpriseCaCert
          onTextChanged: addNetworkPopup.customEnterpriseCaCert = text
        }

        NIconButton {
          icon: "folder-open"
          Layout.alignment: Qt.AlignBottom
          onClicked: caCertPicker.openForAddNetwork()
        }
      }

      NTextInput {
        id: customIdentityInput
        Layout.fillWidth: true
        inputIconName: "user"
        visible: addNetworkPopup.customSecurityKey.indexOf("-eap") !== -1
        placeholderText: I18n.tr("wifi.enterprise.username")
        label: I18n.tr("wifi.enterprise.username")
        text: addNetworkPopup.customIdentity
        onTextChanged: addNetworkPopup.customIdentity = text
      }

      NTextInput {
        id: customPasswordInput
        Layout.fillWidth: true
        inputIconName: "key"
        visible: addNetworkPopup.customSecurityKey !== "open"
        placeholderText: I18n.tr("common.password")
        label: I18n.tr("common.password")
        text: addNetworkPopup.customPassword
        onTextChanged: addNetworkPopup.customPassword = text
        inputItem.echoMode: addNetworkPopup.customShowPassword ? TextInput.Normal : TextInput.Password
        onEditingFinished: {
          if (addNetworkPopup.customSsid.length > 0 && addNetworkPopup.customPassword.length > 0) {
            NosdCore.call("network.connect", {
              ssid: addNetworkPopup.customSsid,
              password: addNetworkPopup.customPassword,
              hidden: addNetworkPopup.customIsHidden,
              security: addNetworkPopup.customSecurityKey,
              identity: addNetworkPopup.customIdentity,
              enterprise: {
                eap: addNetworkPopup.customEnterpriseEap,
                phase2: addNetworkPopup.customEnterprisePhase2,
                anonIdentity: addNetworkPopup.customEnterpriseAnonIdentity,
                caCert: addNetworkPopup.customEnterpriseCaCert
              }
            });
            addNetworkPopup.close();
          }
        }
      }

      RowLayout {
        Layout.fillWidth: true
        spacing: Style.marginM

        NCheckbox {
          Layout.fillWidth: true
          label: I18n.tr("wifi.panel.show-password")
          checked: addNetworkPopup.customShowPassword
          onToggled: checked => addNetworkPopup.customShowPassword = checked
          visible: addNetworkPopup.customSecurityKey !== "open"
        }

        NCheckbox {
          Layout.fillWidth: true
          label: I18n.tr("wifi.panel.hidden-network")
          checked: addNetworkPopup.customIsHidden
          onToggled: checked => addNetworkPopup.customIsHidden = checked
        }
      }

      // Actions
      RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: Style.marginS
        spacing: Style.marginM

        Item {
          Layout.fillWidth: true
        } // Spacer

        NButton {
          text: I18n.tr("common.cancel")
          backgroundColor: Colors.overlay("strong")
          textColor: Colors.onShell
          outlined: false
          onClicked: addNetworkPopup.close()
        }

        NButton {
          text: I18n.tr("common.connect")
          backgroundColor: Colors.accent
          textColor: Colors.onPrimary
          enabled: addNetworkPopup.customSsid.length > 0 && (addNetworkPopup.customSecurityKey === "open" || addNetworkPopup.customPassword.length > 0) && (addNetworkPopup.customSecurityKey.indexOf("-eap") === -1 || addNetworkPopup.customIdentity.length > 0)
          onClicked: {
            NosdCore.call("network.connect", {
              ssid: addNetworkPopup.customSsid,
              password: addNetworkPopup.customPassword,
              hidden: addNetworkPopup.customIsHidden,
              security: addNetworkPopup.customSecurityKey,
              identity: addNetworkPopup.customIdentity,
              enterprise: {
                eap: addNetworkPopup.customEnterpriseEap,
                phase2: addNetworkPopup.customEnterprisePhase2,
                anonIdentity: addNetworkPopup.customEnterpriseAnonIdentity,
                caCert: addNetworkPopup.customEnterpriseCaCert
              }
            });
            addNetworkPopup.close();
          }
        }
      }
    }
  }

  // Shared Delegate — a DDE row in settings (DccRow chrome), a transparent
  // row in the dock popup (`flat`). Connection state reads through the
  // spinner / accent check / status text instead of filled card colors.
  Component {
    id: nboxDelegate
    NDccRow {
      id: networkItem

      required property string ssid
      required property int signal
      required property string security
      required property bool connected
      required property bool existing
      width: wifiListView.width
      height: implicitHeight

      readonly property bool isBusy: root.connectingTo === ssid || root.disconnectingFrom === ssid || root.forgettingNetwork === ssid
      readonly property bool isExpanded: root.infoSsid === ssid
      readonly property bool isEnterprise: NetworkUi.isEnterprise(security)

      plain: root.flat
      // Hover drives the row's secondary actions in both surfaces (§3.2), so
      // it stays interactive even in the flat dock popup — a plain row paints
      // no hover fill of its own, the popup list draws its own.
      interactive: true
      clip: true
      Layout.fillWidth: true

      ColumnLayout {
        id: deviceColumn
        Layout.fillWidth: true
        Layout.margins: root.flat ? Style.marginM : 0
        spacing: Style.marginS

        RowLayout {
          id: deviceLayout
          Layout.fillWidth: true
          spacing: Style.marginM
          Layout.alignment: Qt.AlignVCenter

          NIcon {
            Layout.alignment: Qt.AlignLeft | Qt.AlignVCenter
            horizontalAlignment: Text.AlignLeft
            icon: NetworkUi.getSignalInfo(signal, connected, root.connectivity).icon
            pointSize: Style.fontSizeXXL
            color: Colors.onShell

            MouseArea {
              anchors.fill: parent
              hoverEnabled: true
              onEntered: TooltipService.show(parent, NetworkUi.getSignalInfo(signal, connected, root.connectivity).label + " (" + signal + "%)")
              onExited: TooltipService.hide()
            }
          }

          ColumnLayout {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            spacing: Style.marginXXS

            NText {
              text: ssid
              pointSize: Style.fontSizeM
              font.weight: connected ? Style.fontWeightSemiBold : Style.fontWeightMedium
              elide: Text.ElideRight
              color: Colors.onShell
              Layout.fillWidth: true
              Layout.minimumWidth: 0
            }

            RowLayout {
              Layout.fillWidth: true
              spacing: Style.marginXS

              NIcon {
                icon: NetworkUi.isSecured(security) ? "lock" : "lock-open"
                pointSize: Style.fontSizeXXS
                color: Colors.onShellTertiary
                visible: !connected && root.disconnectingFrom !== ssid && root.forgettingNetwork !== ssid
              }

              NText {
                text: {
                  if (root.disconnectingFrom === ssid) {
                    return I18n.tr("wifi.panel.disconnecting");
                  }
                  if (root.forgettingNetwork === ssid) {
                    return I18n.tr("wifi.panel.forgetting");
                  }
                  if (connected) {
                    switch (root.connectivity) {
                    case "full":
                      return I18n.tr("common.connected");
                    case "limited":
                      return I18n.tr("wifi.panel.internet-limited");
                    case "portal":
                      return I18n.tr("wifi.panel.action-required");
                    default:
                      return root.connectivity;
                    }
                  }
                  return NetworkUi.isSecured(security) ? security : I18n.tr("wifi.panel.security-open");
                }
                pointSize: Style.fontSizeXXS
                color: Colors.onShellTertiary
                elide: Text.ElideRight
                Layout.fillWidth: true
                Layout.minimumWidth: 0
              }

              // Network speed indicators (visible when connected and speed > 0)
              RowLayout {
                visible: (connected && root.connectivity === "full") && (root.rxSpeed > 0 || root.txSpeed > 0)
                spacing: Style.marginXXS
                Layout.leftMargin: Style.marginXS
                Layout.fillWidth: false

                NIcon {
                  visible: root.rxSpeed > 0
                  icon: "arrow-down"
                  pointSize: Style.fontSizeXXS
                  color: Colors.onShellTertiary
                }

                NText {
                  visible: root.rxSpeed > 0
                  text: SysStatUi.formatSpeed(root.rxSpeed)
                  pointSize: Style.fontSizeXXS
                  color: Colors.onShellTertiary
                  elide: Text.ElideNone
                }

                Item {
                  visible: root.rxSpeed > 0 && root.txSpeed > 0
                  width: Style.marginXS
                  height: 1
                }

                NIcon {
                  visible: root.txSpeed > 0
                  icon: "arrow-up"
                  pointSize: Style.fontSizeXXS
                  color: Colors.onShellTertiary
                }

                NText {
                  visible: root.txSpeed > 0
                  text: SysStatUi.formatSpeed(root.txSpeed)
                  pointSize: Style.fontSizeXXS
                  color: Colors.onShellTertiary
                  elide: Text.ElideNone
                }
              }
            }
          }

          NIcon {
            visible: connected && root.disconnectingFrom !== ssid
            icon: "check"
            pointSize: Style.fontSizeXL
            color: Colors.accent
            Layout.alignment: Qt.AlignVCenter
          }

          RowLayout {
            spacing: Style.marginS

            NBusyIndicator {
              visible: networkItem.isBusy
              running: visible && root.effectivelyVisible
              color: Colors.onShell
              size: Style.baseWidgetSize * 0.5
            }

            // Secondary actions surface on the hovered row only (§3.2): the
            // list marks the current network with the accent check and the
            // status line, so a permanent column of identical buttons — or a
            // "Connect" pill on every row — would only repeat it.
            NIconButton {
              visible: networkItem.hovered && connected && root.disconnectingFrom !== ssid
              icon: "info"
              tooltipText: I18n.tr("common.info")
              baseSize: Style.baseWidgetSize * 0.75
              colorBg: Colors.overlay("field")
              colorFg: Colors.onShell
              colorBorder: "transparent"
              colorBorderHover: "transparent"
              onClicked: {
                if (root.infoSsid === ssid) {
                  root.infoSsid = "";
                } else {
                  root.infoSsid = ssid;
                  root.refreshWifiDetails();
                }
              }
            }

            NIconButton {
              visible: networkItem.hovered && !root.showOnlyLists && existing && !connected && !networkItem.isBusy
              icon: "trash"
              tooltipText: I18n.tr("tooltips.forget-network")
              baseSize: Style.baseWidgetSize * 0.75
              colorBg: Colors.overlay("field")
              colorFg: Colors.alert
              colorBorder: "transparent"
              colorBorderHover: "transparent"
              onClicked: root.requestForget(ssid)
            }

            NIconButton {
              id: disconnectButton
              visible: networkItem.hovered && connected && root.disconnectingFrom !== ssid
              icon: "plug-connected-x"
              tooltipText: I18n.tr("common.disconnect")
              baseSize: Style.baseWidgetSize * 0.75
              colorBg: Colors.overlay("field")
              colorFg: Colors.onShell
              colorBorder: "transparent"
              colorBorderHover: "transparent"
              onClicked: NosdCore.call("network.disconnect", {
                                            ssid: ssid
                                          })
            }
          }
        }

        // The row is the connect action (DESIGN §3.2 列表页): pressing anywhere
        // on a saved or open network connects it, secured ones asking for the
        // password first. A TapHandler rather than a MouseArea so the row-end
        // buttons above still take their own clicks.
        TapHandler {
          enabled: !connected && !networkItem.isBusy && !root.connecting && root.passwordSsid !== ssid
          acceptedButtons: Qt.LeftButton
          cursorShape: Qt.PointingHandCursor
          onTapped: {
            if (existing || !NetworkUi.isSecured(security)) {
              root.connectNetwork(ssid, "", false, "", "", {});
            } else {
              root.requestPassword(ssid);
            }
          }
        }

        // Connection info details
        Rectangle {
          visible: networkItem.isExpanded
          Layout.fillWidth: true
          implicitHeight: infoColumn.implicitHeight + Style.margin2S
          radius: Style.settingsFieldRadius
          color: Colors.overlay("field")
          border.width: Style.borderS
          border.color: Colors.borderShell
          clip: true

          onVisibleChanged: {
            if (visible && infoColumn && infoColumn.forceLayout) {
              Qt.callLater(function () {
                infoColumn.forceLayout();
              });
            }
          }

          NIconButton {
            anchors.top: parent.top
            anchors.right: parent.right
            anchors.margins: Style.marginS
            icon: root.detailsGrid ? "layout-list" : "layout-grid"
            tooltipText: root.detailsGrid ? I18n.tr("tooltips.list-view") : I18n.tr("tooltips.grid-view")
            baseSize: Style.baseWidgetSize * 0.65
            onClicked: {
              root.detailsGrid = !root.detailsGrid;
              Settings.data.network.wifiDetailsViewMode = root.detailsGrid ? "grid" : "list";
            }
            z: 1
          }

          GridLayout {
            id: infoColumn
            anchors.fill: parent
            anchors.margins: Style.marginS
            flow: root.detailsGrid ? GridLayout.TopToBottom : GridLayout.LeftToRight
            rows: root.detailsGrid ? 3 : 6
            columns: root.detailsGrid ? 2 : 1
            columnSpacing: Style.marginM
            rowSpacing: Style.marginXS
            onColumnsChanged: {
              if (infoColumn.forceLayout) {
                Qt.callLater(function () {
                  infoColumn.forceLayout();
                });
              }
            }

            // --- Item 1: Interface ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: "network"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                MouseArea {
                  anchors.fill: parent
                  hoverEnabled: true
                  onEntered: TooltipService.show(parent, I18n.tr("wifi.panel.interface"))
                  onExited: TooltipService.hide()
                }
              }
              NText {
                text: root.activeWifiIf || "-"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true
                wrapMode: root.detailsGrid ? Text.NoWrap : Text.WrapAtWordBoundaryOrAnywhere
                elide: root.detailsGrid ? Text.ElideRight : Text.ElideNone
                maximumLineCount: root.detailsGrid ? 1 : 6
                clip: true

                MouseArea {
                  anchors.fill: parent
                  enabled: root.activeWifiIf.length > 0
                  hoverEnabled: true
                  cursorShape: Qt.PointingHandCursor
                  onEntered: TooltipService.show(parent, I18n.tr("tooltips.copy-address"))
                  onExited: TooltipService.hide()
                  onClicked: {
                    const value = root.activeWifiIf || "";
                    if (value.length > 0) {
                      NosdCore.call("clipboard.copy_text", {
                        "text": value
                      });
                      ToastService.showNotice(I18n.tr("common.wifi"), I18n.tr("common.copied-to-clipboard"), "wifi");
                    }
                  }
                }
              }
            }
            // --- Item 2: Band & Channel & Width of channel ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: "router"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                MouseArea {
                  anchors.fill: parent
                  hoverEnabled: true
                  onEntered: TooltipService.show(parent, I18n.tr("common.frequency"))
                  onExited: TooltipService.hide()
                }
              }
              NText {
                text: root.activeWifiDetails.band || "-"
                pointSize: Style.fontSizeXS
                Layout.fillWidth: true
              }
            }
            // --- Item 3: Link Speed ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: "gauge"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                MouseArea {
                  anchors.fill: parent
                  hoverEnabled: true
                  onEntered: TooltipService.show(parent, I18n.tr("wifi.panel.link-speed"))
                  onExited: TooltipService.hide()
                }
              }
              NText {
                text: (root.activeWifiDetails.rateShort && root.activeWifiDetails.rateShort.length > 0) ? root.activeWifiDetails.rateShort : ((root.activeWifiDetails.rate && root.activeWifiDetails.rate.length > 0) ? root.activeWifiDetails.rate : "-")
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true
              }
            }
            // --- Item 4: IPv4 || IPv6 ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: "network"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                MouseArea {
                  anchors.fill: parent
                  hoverEnabled: true
                  onEntered: TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("wifi.panel.ipv4") : I18n.tr("wifi.panel.ipv6"))
                  onExited: TooltipService.hide()
                  onClicked: {
                    root.ipVersion = root.ipVersion === 4 ? 6 : 4;
                    TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("wifi.panel.ipv4") : I18n.tr("wifi.panel.ipv6"));
                  }
                }
              }
              NText {
                text: root.ipVersion === 4 ? (root.activeWifiDetails.ipv4 || "-") : ((root.activeWifiDetails.ipv6 || []).join(", ") || "-")
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true

                MouseArea {
                  anchors.fill: parent
                  enabled: root.ipVersion === 4 ? !!(root.activeWifiDetails.ipv4 && root.activeWifiDetails.ipv4.length > 0) : !!(root.activeWifiDetails.ipv6 && root.activeWifiDetails.ipv6.length > 0)
                  hoverEnabled: true
                  cursorShape: Qt.PointingHandCursor
                  onEntered: TooltipService.show(parent, I18n.tr("tooltips.copy-address"))
                  onExited: TooltipService.hide()
                  onClicked: {
                    const value = root.ipVersion === 4 ? (root.activeWifiDetails.ipv4 || "") : ((root.activeWifiDetails.ipv6 || []).join(", ") || "");
                    if (value.length > 0) {
                      NosdCore.call("clipboard.copy_text", {
                        "text": value
                      });
                      ToastService.showNotice(I18n.tr("common.wifi"), I18n.tr("common.copied-to-clipboard"), "wifi");
                    }
                  }
                }
              }
            }
            // --- Item 5: DNS ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: "world"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                MouseArea {
                  anchors.fill: parent
                  hoverEnabled: true
                  onEntered: TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("wifi.panel.dns") + " (" + I18n.tr("wifi.panel.ipv4") + ")" : I18n.tr("wifi.panel.dns") + " (" + I18n.tr("wifi.panel.ipv6") + ")")
                  onExited: TooltipService.hide()
                  onClicked: {
                    root.ipVersion = root.ipVersion === 4 ? 6 : 4;
                    TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("wifi.panel.dns") + " (" + I18n.tr("wifi.panel.ipv4") + ")" : I18n.tr("wifi.panel.dns") + " (" + I18n.tr("wifi.panel.ipv6") + ")");
                  }
                }
              }
              NText {
                text: root.ipVersion === 4 ? ((root.activeWifiDetails.dns4 || []).join(", ") || "-") : ((root.activeWifiDetails.dns6 || []).join(", ") || "-")
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true

                MouseArea {
                  anchors.fill: parent
                  enabled: root.ipVersion === 4 ? !!(root.activeWifiDetails.dns4 && root.activeWifiDetails.dns4.length > 0) : !!(root.activeWifiDetails.dns6 && root.activeWifiDetails.dns6.length > 0)
                  hoverEnabled: true
                  cursorShape: Qt.PointingHandCursor
                  onEntered: TooltipService.show(parent, I18n.tr("tooltips.copy-address"))
                  onExited: TooltipService.hide()
                  onClicked: {
                    const value = root.ipVersion === 4 ? ((root.activeWifiDetails.dns4 || []).join(", ") || "") : ((root.activeWifiDetails.dns6 || []).join(", ") || "");
                    if (value.length > 0) {
                      NosdCore.call("clipboard.copy_text", {
                        "text": value
                      });
                      ToastService.showNotice(I18n.tr("common.wifi"), I18n.tr("common.copied-to-clipboard"), "wifi");
                    }
                  }
                }
              }
            }
            // --- Item 6: Gateway ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: "router"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                MouseArea {
                  anchors.fill: parent
                  hoverEnabled: true
                  onEntered: TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("common.gateway") + " (" + I18n.tr("wifi.panel.ipv4") + ")" : I18n.tr("common.gateway") + " (" + I18n.tr("wifi.panel.ipv6") + ")")
                  onExited: TooltipService.hide()
                  onClicked: {
                    root.ipVersion = root.ipVersion === 4 ? 6 : 4;
                    TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("common.gateway") + " (" + I18n.tr("wifi.panel.ipv4") + ")" : I18n.tr("common.gateway") + " (" + I18n.tr("wifi.panel.ipv6") + ")");
                  }
                }
              }
              NText {
                text: root.ipVersion === 4 ? (root.activeWifiDetails.gateway4 || "-") : ((root.activeWifiDetails.gateway6 || []).join(", ") || "-")
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true

                MouseArea {
                  anchors.fill: parent
                  enabled: root.ipVersion === 4 ? !!(root.activeWifiDetails.gateway4 && root.activeWifiDetails.gateway4.length > 0) : !!(root.activeWifiDetails.gateway6 && root.activeWifiDetails.gateway6.length > 0)
                  hoverEnabled: true
                  cursorShape: Qt.PointingHandCursor
                  onEntered: TooltipService.show(parent, I18n.tr("tooltips.copy-address"))
                  onExited: TooltipService.hide()
                  onClicked: {
                    const value = root.ipVersion === 4 ? (root.activeWifiDetails.gateway4 || "") : ((root.activeWifiDetails.gateway6 || []).join(", ") || "");
                    if (value.length > 0) {
                      NosdCore.call("clipboard.copy_text", {
                        "text": value
                      });
                      ToastService.showNotice(I18n.tr("common.wifi"), I18n.tr("common.copied-to-clipboard"), "wifi");
                    }
                  }
                }
              }
            }
          }
        }

        // Password input overlay-style within card
        Rectangle {
          visible: root.passwordSsid === ssid && !networkItem.isBusy
          Layout.fillWidth: true
          height: passwordLayout.implicitHeight + Style.margin2S
          color: Colors.overlay("field")
          border.color: Colors.borderShell
          border.width: Style.borderS
          radius: Style.settingsFieldRadius

          ColumnLayout {
            id: passwordLayout
            anchors.fill: parent
            anchors.margins: Style.marginS
            spacing: Style.marginS

            // Inputs Container
            ColumnLayout {
              Layout.fillWidth: true
              spacing: Style.marginS

              // Enterprise Configuration
              ColumnLayout {
                visible: networkItem.isEnterprise
                Layout.fillWidth: true
                spacing: Style.marginS

                NComboBox {
                  Layout.fillWidth: true
                  label: I18n.tr("wifi.enterprise.eap-method")
                  model: [
                    {
                      key: "peap",
                      name: "PEAP"
                    },
                    {
                      key: "ttls",
                      name: "TTLS"
                    }
                  ]
                  currentKey: root.enterpriseEap
                  onSelected: key => root.enterpriseEap = key
                }

                NComboBox {
                  Layout.fillWidth: true
                  label: I18n.tr("wifi.enterprise.phase2-auth")
                  model: [
                    {
                      key: "mschapv2",
                      name: "MSCHAPv2"
                    },
                    {
                      key: "pap",
                      name: "PAP"
                    },
                    {
                      key: "mschap",
                      name: "MSCHAP"
                    },
                    {
                      key: "chap",
                      name: "CHAP"
                    }
                  ]
                  currentKey: root.enterprisePhase2
                  onSelected: key => root.enterprisePhase2 = key
                }

                RowLayout {
                  Layout.fillWidth: true
                  spacing: Style.marginS

                  Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: Style.baseWidgetSize * 0.9
                    radius: Style.settingsFieldRadius
                    color: Colors.overlay("strong")
                    border.color: caCertInput.activeFocus ? Colors.accent : Colors.borderShell
                    border.width: Style.borderS

                    TextInput {
                      id: caCertInput
                      anchors.left: parent.left
                      anchors.right: parent.right
                      anchors.verticalCenter: parent.verticalCenter
                      anchors.margins: Style.marginS
                      font.family: Settings.data.ui.fontFixed
                      font.pointSize: Style.fontSizeS
                      color: Colors.onShell
                      selectByMouse: true
                      text: root.enterpriseCaCert
                      onTextChanged: root.enterpriseCaCert = text

                      NText {
                        visible: parent.text.length === 0
                        anchors.verticalCenter: parent.verticalCenter
                        text: I18n.tr("wifi.enterprise.ca-cert")
                        color: Colors.onShellTertiary
                        pointSize: Style.fontSizeS
                      }
                    }
                  }

                  NIconButton {
                    icon: "folder-open"
                    baseSize: Style.baseWidgetSize * 0.75
                    onClicked: caCertPicker.openForInline()
                  }
                }
              }

              // Anonymous Identity field (Enterprise only)
              Rectangle {
                visible: networkItem.isEnterprise
                Layout.fillWidth: true
                Layout.preferredHeight: Style.baseWidgetSize * 0.9
                radius: Style.settingsFieldRadius
                color: Colors.overlay("strong")
                border.color: anonIdentityInput.activeFocus ? Colors.accent : Colors.borderShell
                border.width: Style.borderS

                TextInput {
                  id: anonIdentityInput
                  anchors.left: parent.left
                  anchors.right: parent.right
                  anchors.verticalCenter: parent.verticalCenter
                  anchors.margins: Style.marginS
                  font.family: Settings.data.ui.fontFixed
                  font.pointSize: Style.fontSizeS
                  color: Colors.onShell
                  selectByMouse: true
                  text: root.enterpriseAnonIdentity
                  onTextChanged: root.enterpriseAnonIdentity = text
                  onEditingFinished: identityInput.forceActiveFocus()

                  NText {
                    visible: parent.text.length === 0
                    anchors.verticalCenter: parent.verticalCenter
                    text: I18n.tr("wifi.enterprise.anonymous-identity")
                    color: Colors.onShellTertiary
                    pointSize: Style.fontSizeS
                  }
                }
              }

              // Identity field (Enterprise only)
              Rectangle {
                visible: networkItem.isEnterprise
                Layout.fillWidth: true
                Layout.preferredHeight: Style.baseWidgetSize * 0.9
                radius: Style.settingsFieldRadius
                color: Colors.overlay("strong")
                border.color: identityInput.activeFocus ? Colors.accent : Colors.borderShell
                border.width: Style.borderS

                TextInput {
                  id: identityInput
                  anchors.left: parent.left
                  anchors.right: parent.right
                  anchors.verticalCenter: parent.verticalCenter
                  anchors.margins: Style.marginS
                  font.family: Settings.data.ui.fontFixed
                  font.pointSize: Style.fontSizeS
                  color: Colors.onShell
                  selectByMouse: true
                  onVisibleChanged: {
                    if (visible) {
                      forceActiveFocus();
                    }
                  }
                  onEditingFinished: pwdInput.forceActiveFocus()

                  NText {
                    visible: parent.text.length === 0
                    anchors.verticalCenter: parent.verticalCenter
                    text: I18n.tr("wifi.enterprise.username")
                    color: Colors.onShellTertiary
                    pointSize: Style.fontSizeS
                  }
                }
              }

              // Password field
              Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: Style.baseWidgetSize * 0.9
                radius: Style.settingsFieldRadius
                color: Colors.overlay("strong")
                border.color: pwdInput.activeFocus ? Colors.accent : Colors.borderShell
                border.width: Style.borderS

                TextInput {
                  id: pwdInput
                  anchors.left: parent.left
                  anchors.right: parent.right
                  anchors.verticalCenter: parent.verticalCenter
                  anchors.margins: Style.marginS
                  font.family: Settings.data.ui.fontFixed
                  font.pointSize: Style.fontSizeS
                  color: Colors.onShell
                  echoMode: TextInput.Password
                  selectByMouse: true
                  passwordCharacter: "●"
                  onVisibleChanged: {
                    if (visible && !networkItem.isEnterprise) {
                      forceActiveFocus();
                    }
                  }
                  onEditingFinished: {
                    if (text && !root.connecting) {
                      if (!networkItem.isEnterprise || identityInput.text.length > 0) {
                        root.submitPassword(ssid, text, identityInput.text);
                      }
                    }
                  }

                  NText {
                    visible: parent.text.length === 0
                    anchors.verticalCenter: parent.verticalCenter
                    text: networkItem.isEnterprise ? I18n.tr("wifi.enterprise.password") : I18n.tr("wifi.panel.enter-password")
                    color: Colors.onShellTertiary
                    pointSize: Style.fontSizeS
                  }
                }
              }
            }

            RowLayout {
              Layout.fillWidth: true
              spacing: Style.marginS

              Item {
                Layout.fillWidth: true
              }

              NButton {
                text: I18n.tr("common.connect")
                fontSize: Style.fontSizeS
                enabled: pwdInput.text.length > 0 && (!networkItem.isEnterprise || identityInput.text.length > 0) && !root.connecting
                outlined: true
                onClicked: root.submitPassword(ssid, pwdInput.text, identityInput.text)
              }

              NIconButton {
                icon: "close"
                baseSize: Style.baseWidgetSize * 0.75
                onClicked: root.cancelPassword()
              }
            }
          }
        }

        // Forget network confirmation within card
        Rectangle {
          visible: root.expandedSsid === ssid && !networkItem.isBusy
          Layout.fillWidth: true
          height: forgetRow.implicitHeight + Style.margin2S
          color: Colors.overlay("field")
          radius: Style.settingsFieldRadius
          border.width: Style.borderS
          border.color: Colors.borderShell

          RowLayout {
            id: forgetRow
            anchors.fill: parent
            anchors.margins: Style.marginS
            spacing: Style.marginM

            RowLayout {
              NIcon {
                icon: "trash"
                pointSize: Style.fontSizeL
                color: Colors.alert
              }

              NText {
                text: I18n.tr("wifi.panel.forget-network")
                pointSize: Style.fontSizeS
                color: Colors.alert
                Layout.fillWidth: true
              }
            }

            NButton {
              id: forgetButton
              text: I18n.tr("wifi.panel.forget")
              fontSize: Style.fontSizeXXS
              backgroundColor: Colors.alert
              outlined: !forgetButton.hovered
              onClicked: root.confirmForget(ssid)
            }

            NIconButton {
              icon: "close"
              baseSize: Style.baseWidgetSize * 0.75
              onClicked: root.cancelForget()
            }
          }
        }
      }
    }
  }

  NFilePicker {
    id: caCertPicker
    title: I18n.tr("wifi.enterprise.ca-cert")
    nameFilters: ["*.pem", "*.crt", "*.cer", "*.der", "*"]

    property bool isForAddNetwork: false

    function openForInline() {
      isForAddNetwork = false;
      openFilePicker();
    }

    function openForAddNetwork() {
      isForAddNetwork = true;
      openFilePicker();
    }

    onAccepted: paths => {
      if (paths.length > 0) {
        if (isForAddNetwork) {
          addNetworkPopup.customEnterpriseCaCert = paths[0];
        } else {
          root.enterpriseCaCert = paths[0];
        }
      }
    }
  }
}
