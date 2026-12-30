pragma Singleton

import QtQuick
import Quickshell
import qs.Commons
import qs.Services.UI

// 前端性能模式（关闭模糊/阴影/动画）是易失的界面状态，不属于 daemon 硬件模型。
Singleton {
  id: root

  property bool performanceMode: false

  function togglePerformanceMode() {
    performanceMode = !performanceMode;
  }

  function setPerformanceMode(value) {
    performanceMode = value === true;
  }

  onPerformanceModeChanged: {
    if (performanceMode) {
      ToastService.showNotice(I18n.tr("toast.performance-mode.label"), I18n.tr("toast.performance-mode.enabled"), "rocket");
    } else {
      ToastService.showNotice(I18n.tr("toast.performance-mode.label"), I18n.tr("toast.performance-mode.disabled"), "rocket-off");
    }
  }
}
