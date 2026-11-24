pragma Singleton

import QtQuick
import Quickshell
import qs.Commons
import qs.Services.Plugins

Singleton {
  id: root

  signal pluginProviderRegistryUpdated

  // DesktopEntries emits once per discovered file during its asynchronous scan.
  // Keep one debounced snapshot for all per-screen launcher models instead of
  // making every model rescan the shared service independently.
  property var applicationEntries: []
  property var _desktopApplications: null

  Timer {
    id: applicationsRefreshDebounce
    interval: 400
    repeat: false
    onTriggered: root.refreshApplications()
  }

  property int _applicationRefreshAttempts: 0
  Timer {
    id: applicationsAvailabilityRetry
    interval: 250
    repeat: false
    onTriggered: root.refreshApplications()
  }

  Connections {
    target: root._desktopApplications
    function onValuesChanged() {
      root._applicationRefreshAttempts = 0;
      applicationsRefreshDebounce.restart();
    }
  }

  Component.onCompleted: root.refreshApplications()

  function refreshApplications() {
    if (typeof DesktopEntries === "undefined" || !DesktopEntries.applications) {
      // DesktopEntries may be exposed after this singleton completes. Retry a
      // bounded number of times so cold starts do not permanently lose the
      // initial application snapshot when Connections first targeted null.
      if (_applicationRefreshAttempts < 20) {
        _applicationRefreshAttempts++;
        applicationsAvailabilityRetry.restart();
      }
      return;
    }
    _applicationRefreshAttempts = 0;
    if (_desktopApplications !== DesktopEntries.applications)
      _desktopApplications = DesktopEntries.applications;
    applicationEntries = (DesktopEntries.applications.values || []).slice();
  }

  // Plugin provider storage
  property var pluginProviders: ({}) // { "plugin:pluginId": component }
  property var pluginProviderMetadata: ({}) // { "plugin:pluginId": metadata }

  // Provider components are shared, but each LauncherModel owns its provider
  // instance. A provider stores its launcher reference and therefore cannot be
  // safely shared between screens.

  function init() {
    Logger.i("LauncherProviderRegistry", "Service started");
  }

  // Register a plugin launcher provider. LauncherModel creates one owned
  // instance per screen when it receives pluginProviderRegistryUpdated.
  function registerPluginProvider(pluginId, component, metadata) {
    if (!pluginId || !component) {
      Logger.e("LauncherProviderRegistry", "Cannot register plugin provider: invalid parameters");
      return false;
    }

    var providerId = "plugin:" + pluginId;

    // Re-registration is how plugin reload replaces a component. Existing
    // launcher models receive the signal below and replace their own instances.
    pluginProviders[providerId] = component;
    pluginProviderMetadata[providerId] = metadata || {};
    Logger.i("LauncherProviderRegistry", "Registered plugin provider:", providerId);

    root.pluginProviderRegistryUpdated();
    return true;
  }

  // Unregister a plugin launcher provider
  function unregisterPluginProvider(pluginId) {
    var providerId = "plugin:" + pluginId;

    if (!pluginProviders[providerId]) {
      Logger.w("LauncherProviderRegistry", "Plugin provider not registered:", providerId);
      return false;
    }

    delete pluginProviders[providerId];
    delete pluginProviderMetadata[providerId];

    Logger.i("LauncherProviderRegistry", "Unregistered plugin provider:", providerId);
    root.pluginProviderRegistryUpdated();
    return true;
  }

  // Get list of registered plugin provider IDs
  function getPluginProviders() {
    return Object.keys(pluginProviders);
  }

  // Create a provider instance owned by a LauncherModel. The owner keeps the
  // provider alive exactly as long as that model and prevents cross-screen
  // launcher references from overwriting one another. Inject the launcher
  // before init() so providers can safely use it while loading their data.
  function createProviderInstance(providerId, owner) {
    var component = pluginProviders[providerId];
    if (!component || !owner)
      return null;

    var pluginId = providerId.substring("plugin:".length);
    var pluginApi = PluginService.getPluginAPI(pluginId);
    if (!pluginApi)
      return null;

    var instance = component.createObject(owner, {
                                            pluginApi: pluginApi,
                                            launcher: owner
                                          });
    if (!instance)
      return null;
    if (instance.init)
      instance.init();
    return instance;
  }

  // Get provider component by ID
  function getProviderComponent(providerId) {
    return pluginProviders[providerId] || null;
  }

  // Get provider metadata by ID
  function getProviderMetadata(providerId) {
    return pluginProviderMetadata[providerId] || null;
  }

  // Check if ID is a plugin provider
  function isPluginProvider(id) {
    return id.startsWith("plugin:");
  }

  // Check if provider exists
  function hasProvider(providerId) {
    return providerId in pluginProviders;
  }
}
