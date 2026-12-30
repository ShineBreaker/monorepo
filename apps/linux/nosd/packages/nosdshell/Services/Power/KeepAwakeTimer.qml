pragma Singleton

import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons
import qs.Services.UI

// 手动保持唤醒的倒计时是界面侧状态；实际抑制由 daemon 的 hardware.inhibit 持有。
Singleton {
  id: root

  property var timeout: null // 秒；null 表示无手动超时

  function _manualActive() {
    return NosdCore.topic("hardware.inhibit").data.manualActive === true;
  }

  Timer {
    id: inhibitorTimeout
    repeat: true
    interval: 1000
    onTriggered: {
      if (root.timeout === null) {
        inhibitorTimeout.stop();
        return;
      }
      root.timeout -= 1;
      if (root.timeout <= 0)
        root.removeManualInhibitor();
    }
  }

  function manualToggle() {
    root.timeout = null;
    inhibitorTimeout.stop();
    if (root._manualActive()) {
      root.removeManualInhibitor();
      return false;
    }
    root.addManualInhibitor(null);
    return true;
  }

  function changeTimeout(delta) {
    if (root.timeout === null && delta < 0)
      return;
    if (root.timeout === null && delta > 0) {
      root.addManualInhibitor(delta);
      return;
    }
    if (root.timeout + delta <= 0) {
      root.removeManualInhibitor();
      return;
    }
    if (root.timeout + delta > 0) {
      root.addManualInhibitor(root.timeout + delta);
    }
  }

  function removeManualInhibitor() {
    if (root.timeout !== null) {
      root.timeout = null;
      if (inhibitorTimeout.running)
        inhibitorTimeout.stop();
    }
    if (root._manualActive()) {
      NosdCore.call("hardware.set_inhibit", {
        "enabled": false,
        "holder": "manual"
      });
      ToastService.showNotice(I18n.tr("tooltips.keep-awake"), I18n.tr("common.disabled"), "keep-awake-off");
      Logger.i("KeepAwake", "Manual inhibition disabled");
    }
  }

  function addManualInhibitor(timeoutSec) {
    if (!root._manualActive()) {
      NosdCore.call("hardware.set_inhibit", {
        "enabled": true,
        "holder": "manual",
        "reason": I18n.tr("system.user-requested")
      });
      ToastService.showNotice(I18n.tr("tooltips.keep-awake"), I18n.tr("common.enabled"), "keep-awake-on");
    }
    if (timeoutSec === null && root.timeout === null) {
      Logger.i("KeepAwake", "Manual inhibition enabled");
      return;
    }
    if (timeoutSec !== null && root.timeout === null) {
      root.timeout = timeoutSec;
      inhibitorTimeout.start();
      Logger.i("KeepAwake", "Manual inhibition enabled with timeout:", timeoutSec);
      return;
    }
    if (timeoutSec !== null && root.timeout !== null) {
      root.timeout = timeoutSec;
      Logger.i("KeepAwake", "Manual inhibition timeout changed to:", timeoutSec);
      return;
    }
    if (timeoutSec === null && root.timeout !== null) {
      root.timeout = null;
      inhibitorTimeout.stop();
      Logger.i("KeepAwake", "Manual inhibition timeout cleared");
    }
  }
}
