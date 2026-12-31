import Nosd.Core 1.0
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Power
import qs.Widgets

NIconButtonHot {
  id: root

  property ShellScreen screen

  readonly property bool isInhibited: NosdCore.topic("hardware.inhibit").data.inhibited === true

  icon: root.isInhibited ? "keep-awake-on" : "keep-awake-off"
  hot: root.isInhibited
  tooltipText: I18n.tr("tooltips.keep-awake")
  onClicked: KeepAwakeTimer.manualToggle()
}
