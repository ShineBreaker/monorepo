import QtQuick
import Quickshell
import qs.Services.UI

// One MainScreen panel slot: the Loader stays inactive until
// PanelService.getPanel() invokes the synchronous factory registered for this
// screen. Activating the Loader creates and registers the panel before the
// factory returns, so every caller still gets a live instance immediately.
Item {
  id: slot
  anchors.fill: parent

  property string panelName: ""
  property Component panelComponent: null
  property ShellScreen screen: null

  readonly property string panelKey: panelName + "-" + (screen?.name || "unknown")

  property string _factoryKey: ""

  function _registerFactory() {
    var key = (panelName && panelComponent && screen && screen.name) ? panelName + "-" + screen.name : "";
    if (key === _factoryKey)
      return;
    _unregisterFactory();
    if (key === "")
      return;
    PanelService.registerPanelFactory(key, function () {
      return slot.instantiate();
    });
    _factoryKey = key;
  }

  function _unregisterFactory() {
    if (_factoryKey === "")
      return;
    PanelService.unregisterPanelFactory(_factoryKey);
    _factoryKey = "";
  }

  function instantiate() {
    if (!loader.active)
      loader.active = true;
    if (loader.item && loader.item._unloadHost !== undefined) {
      loader.item._unloadHost = function () {
        if (!loader.active)
          return;
        // A reopen between scheduling and this call cancels the unload.
        if (loader.item && loader.item.isPanelOpen)
          return;
        loader.active = false;
      };
    }
    return loader.item || PanelService.registeredPanels[panelKey] || null;
  }

  Component.onCompleted: _registerFactory()
  Component.onDestruction: _unregisterFactory()
  onScreenChanged: _registerFactory()
  onPanelNameChanged: _registerFactory()

  Loader {
    id: loader
    anchors.fill: parent
    active: false
    asynchronous: false
    sourceComponent: slot.panelComponent
  }
}
