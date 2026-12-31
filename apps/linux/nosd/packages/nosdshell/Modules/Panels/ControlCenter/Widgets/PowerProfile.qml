import Nosd.Core 1.0
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Hardware
import qs.Services.Power
import qs.Widgets

// Performance
NIconButtonHot {
  id: root

  property ShellScreen screen

  readonly property var profileData: NosdCore.topic("hardware.power_profile").data
  readonly property int profileRev: NosdCore.topic("hardware.power_profile").rev
  readonly property bool profilesAvailable: root.profileRev >= 0 && root.profileData.available === true
  readonly property string activeProfile: root.profilesAvailable ? (root.profileData.activeProfile || "balanced") : ""
  readonly property bool hasPP: root.profilesAvailable

  function cycleProfile() {
    if (!root.profilesAvailable)
      return;
    const next = HardwareUi.nextPowerProfile(root.activeProfile, false);
    if (next !== root.activeProfile) {
      NosdCore.call("hardware.set_power_profile", {
        "profile": next
      });
    }
  }

  enabled: hasPP
  icon: HardwareUi.powerProfileIcon(root.activeProfile, root.profilesAvailable)
  hot: !HardwareUi.powerProfileIsDefault(root.activeProfile, root.profilesAvailable)
  tooltipText: I18n.tr("control-center.power-profile.tooltip-action")
  onClicked: root.cycleProfile()
}
