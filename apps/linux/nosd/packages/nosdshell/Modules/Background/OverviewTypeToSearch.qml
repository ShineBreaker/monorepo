import Nosd.Core 1.0
import QtQuick
import Quickshell
import Quickshell.Wayland
import qs.Services.UI

// 内置承接原 niri-overview-launcher 插件：Niri overview 模式下直接打字
// 呼出启动器并带入首字符。插件文件保留给后续清理，verify 默认禁用插件。
Item {
  id: root

  readonly property var compositorState: NosdCore.topic("compositor.state").data
  readonly property bool inOverview: compositorState.isNiri === true && compositorState.overviewActive === true
  property bool launcherOpen: false

  Connections {
    target: NosdCore.topic("compositor.state")

    function onRevChanged() {
      if (root.compositorState.overviewActive !== true) {
        root.launcherOpen = false;
      }
    }
  }

  Connections {
    target: LauncherState

    function onClosed() {
      // 用户启动应用或关掉启动器：同时退出 overview。
      if (root.launcherOpen && root.inOverview) {
        NosdCore.call("compositor.toggle_overview", {});
      }
      root.launcherOpen = false;
    }
  }

  Variants {
    id: overlayVariants
    model: Quickshell.screens

    PanelWindow {
      id: overlayWindow
      required property var modelData
      readonly property bool isActiveScreen: true

      screen: modelData
      visible: root.inOverview
      color: "transparent"

      WlrLayershell.namespace: "nosdshell:overview-type-to-search"
      WlrLayershell.layer: WlrLayer.Overlay
      WlrLayershell.exclusionMode: ExclusionMode.Ignore
      WlrLayershell.keyboardFocus: {
        if (!root.inOverview)
          return WlrKeyboardFocus.None;
        if (root.launcherOpen)
          return WlrKeyboardFocus.None;
        if (!isActiveScreen)
          return WlrKeyboardFocus.None;
        return WlrKeyboardFocus.Exclusive;
      }

      anchors {
        top: true
        left: true
        right: true
        bottom: true
      }

      // 空 mask 让窗口可点击穿透。
      mask: Region {
        item: null
      }

      FocusScope {
        id: keyboardFocusScope
        anchors.fill: parent
        focus: true
        Keys.onPressed: event => {
          if ([Qt.Key_Escape, Qt.Key_Return].includes(event.key)) {
            NosdCore.call("compositor.toggle_overview", {});
            event.accepted = true;
            return;
          }
          if (event.key === Qt.Key_Left) {
            NosdCore.call("compositor.action", {
              action: "focus-column-left"
            });
            event.accepted = true;
            return;
          }
          if (event.key === Qt.Key_Right) {
            NosdCore.call("compositor.action", {
              action: "focus-column-right"
            });
            event.accepted = true;
            return;
          }
          if (event.key === Qt.Key_Up) {
            NosdCore.call("compositor.action", {
              action: "focus-workspace-up"
            });
            event.accepted = true;
            return;
          }
          if (event.key === Qt.Key_Down) {
            NosdCore.call("compositor.action", {
              action: "focus-workspace-down"
            });
            event.accepted = true;
            return;
          }
          if ([Qt.Key_Tab, Qt.Key_Shift, Qt.Key_Control, Qt.Key_Alt, Qt.Key_Meta].includes(event.key)) {
            event.accepted = false;
            return;
          }
          if (event.modifiers & (Qt.ControlModifier | Qt.MetaModifier)) {
            event.accepted = false;
            return;
          }
          if ([Qt.Key_Delete, Qt.Key_Backspace].includes(event.key)) {
            event.accepted = false;
            return;
          }
          if (event.isAutoRepeat) {
            event.accepted = false;
            return;
          }
          if (!event.text || event.text.trim() === "") {
            event.accepted = false;
            return;
          }
          if (!LauncherState.isOpen(screen)) {
            LauncherState.openWithSearch(screen, event.text);
          }
          root.launcherOpen = true;
          event.accepted = true;
        }
      }
    }
  }
}
