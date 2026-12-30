import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Services.UPower
import Quickshell.Wayland
import qs.Commons
import qs.Modules.Bar.Extras
import qs.Modules.Dock
import qs.Modules.Notification
import qs.Services.Debug
import qs.Services.Media
import qs.Services.UI
import qs.Widgets
import "../../Commons/WorkspaceQuery.js" as WorkspaceQuery

// Bar Component
Item {
  id: root

  // This property will be set by MainScreen
  property ShellScreen screen: null

  // Filter widgets to only include those that exist in the registry
  // This prevents errors when plugins are missing or widgets are being cleaned up
  function filterValidWidgets(widgets: list<var>): list<var> {
    if (!widgets)
      return [];
    return widgets.filter(function (w) {
      return w && w.id && BarWidgetRegistry.hasWidget(w.id);
    });
  }

  // Hot corner: trigger click on first widget in a section
  function triggerFirstWidgetInSection(sectionName: string) {
    var widgets = BarService.getWidgetsBySection(sectionName, screen?.name);
    for (var i = 0; i < widgets.length; i++) {
      var widget = widgets[i];
      if (widget && widget.visible && widget.widgetId !== "Spacer") {
        if (typeof widget.clicked === "function") {
          widget.clicked();
        }
        return;
      }
    }
  }

  // Hot corner: trigger click on last widget in a section
  function triggerLastWidgetInSection(sectionName: string) {
    var widgets = BarService.getWidgetsBySection(sectionName, screen?.name);
    for (var i = widgets.length - 1; i >= 0; i--) {
      var widget = widgets[i];
      if (widget && widget.visible && widget.widgetId !== "Spacer") {
        if (typeof widget.clicked === "function") {
          widget.clicked();
        }
        return;
      }
    }
  }

  // Expose bar region for click-through mask
  readonly property var barRegion: barContentLoader.item?.children[0] || null

  // Expose the actual bar Item for unified background system
  readonly property var barItem: barRegion

  // Bar positioning properties (per-screen)
  readonly property string barPosition: Settings.getBarPositionForScreen(screen?.name)
  readonly property bool barIsVertical: barPosition === "left" || barPosition === "right"
  readonly property bool barFloating: Settings.isBarFloating()

  // Bar density (per-screen)
  readonly property string barDensity: Settings.getBarDensityForScreen(screen?.name)
  readonly property bool efficientMode: Settings.data.dock.mode === "efficient"

  // Bar sizing (efficient mode: dock.iconSize x 1.2, density is inert)
  readonly property real barHeight: Style.getBarHeightForScreen(screen?.name)
  readonly property real capsuleHeight: Style.getCapsuleHeightForScreen(screen?.name)
  readonly property real barFontSize: Style.getBarFontSizeForScreen(screen?.name)

  // Bar widgets (per-screen) - initial configuration
  // Note: Updates are handled via Connections to BarService.widgetsRevisionChanged
  readonly property var barWidgets: Settings.getBarWidgetsForScreen(screen?.name)

  // Stable ListModels for each section - prevents Repeater recreation on settings changes
  property ListModel leftWidgetsModel: ListModel {}
  property ListModel centerWidgetsModel: ListModel {}
  property ListModel rightWidgetsModel: ListModel {}

  // Guard: set when Bar is destroyed; prevents Qt.callLater callbacks from running
  // during/after teardown (avoids SIGSEGV in QV4::Object::insertMember when rapid
  // workspace switch causes load/unload overlap with async widget incubation)
  property bool _destroyed: false
  // Name this bar registered its scene under in DebugService ("" = not yet —
  // screen lands after Component.onCompleted).
  property string _dbgName: ""
  Component.onDestruction: {
    root._destroyed = true;
    if (root._dbgName !== "") {
      DebugService.unregisterRoot(root._dbgName);
    }
  }

  // Widgets that absorb a zone's leftover space via Layout.fillWidth/fillHeight
  // (the DDE task list). The section stretch below exists only for these: a
  // stretched RowLayout/ColumnLayout with no filling delegate makes Qt
  // distribute the surplus across every delegate proportional to its implicit
  // size — which pushed e.g. Launcher and Workspace hundreds of px apart.
  function widgetFillsZone(widgetId: string): bool {
    // Taskbar: the task list occupies the zone's remainder (DESIGN §3.1.3);
    // Spacer: the documented 伸缩空白 (§3.1.4).
    return widgetId === "Taskbar" || widgetId === "Spacer";
  }

  function zoneHasFill(model): bool {
    // widgetsRevision is the models' rebuild signal: syncWidgetModel mutates
    // the ListModels outside the binding system.
    void BarService.widgetsRevision;
    for (var i = 0; i < model.count; i++) {
      if (widgetFillsZone(model.get(i).wid))
        return true;
    }
    return false;
  }

  // Sync a ListModel with widget data, preserving delegates when only settings change
  function syncWidgetModel(model, newWidgets) {
    var validWidgets = filterValidWidgets(newWidgets);

    // Build list of current IDs in model
    var currentIds = [];
    for (var i = 0; i < model.count; i++) {
      currentIds.push(model.get(i).wid);
    }

    // Build list of new IDs
    var newIds = validWidgets.map(w => w.id);

    // Check if structure changed (different IDs or order)
    var structureChanged = currentIds.length !== newIds.length;
    if (!structureChanged) {
      for (var i = 0; i < currentIds.length; i++) {
        if (currentIds[i] !== newIds[i]) {
          structureChanged = true;
          break;
        }
      }
    }

    Logger.d("Bar", "syncWidgetModel:", currentIds.join("|"), "→", newIds.join("|"), "changed:", structureChanged);

    if (structureChanged) {
      // Rebuild model - IDs changed. Rows carry the widget id as `wid`
      // (never `id` — `id` can't be a required property and model.<role>
      // binding reads crash on wrapper capture, DESIGN §1.7).
      model.clear();
      for (var i = 0; i < validWidgets.length; i++) {
        model.append({
                       "wid": validWidgets[i].id
                     });
      }
    }
    // If structure didn't change, delegates are preserved and will read fresh settings
  }

  // Sync models when widget revision changes
  // Note: We use Connections instead of onBarWidgetsChanged because getBarWidgetsForScreen
  // returns the same object reference (Settings.data.bar.widgets) even when content changes,
  // so QML won't detect the change via property binding.
  Connections {
    target: BarService
    function onWidgetsRevisionChanged() {
      Logger.d("Bar", "onWidgetsRevisionChanged, revision:", BarService.widgetsRevision, "screen:", root.screen?.name);
      Qt.callLater(root._syncFromRevision);
    }
  }

  function _syncFromRevision() {
    if (root._destroyed)
      return;
    var widgets = Settings.getBarWidgetsForScreen(screen?.name);
    if (widgets) {
      syncWidgetModel(leftWidgetsModel, widgets.left);
      syncWidgetModel(centerWidgetsModel, widgets.center);
      syncWidgetModel(rightWidgetsModel, widgets.right);
    }
  }

  // Efficient mode synthesizes the sections from dock.plugins — re-sync when it changes
  Connections {
    target: Settings.data.dock
    function onPluginsChanged() {
      Qt.callLater(root._syncFromRevision);
    }
  }

  // Plugin widgets register after the first sync — filterValidWidgets would
  // otherwise drop them from the models until the next settings change.
  Connections {
    target: BarWidgetRegistry
    function onPluginWidgetRegistryUpdated() {
      Qt.callLater(root._syncFromRevision);
    }
  }

  // Initialize models — deferred to next event-loop tick via Qt.callLater to avoid
  // re-entrant incubation: Component.onCompleted fires during QQmlObjectCreator::finalize,
  // and ListModel.append synchronously creates Repeater delegates whose own finalization
  // can corrupt the V4 heap (SIGSEGV in QV4::Object::insertMember).
  Component.onCompleted: {
    Logger.d("Bar", "Bar Component.onCompleted for screen:", screen?.name);
    Qt.callLater(root._initModels);
  }

  function _initModels() {
    if (root._destroyed)
      return;
    var widgets = Settings.getBarWidgetsForScreen(screen?.name);
    if (widgets) {
      syncWidgetModel(leftWidgetsModel, widgets.left);
      syncWidgetModel(centerWidgetsModel, widgets.center);
      syncWidgetModel(rightWidgetsModel, widgets.right);
    }
  }

  // Fill the parent (the Loader)
  anchors.fill: parent

  // Register bar when screen becomes available
  onScreenChanged: {
    if (screen && screen.name) {
      Logger.d("Bar", "Bar screen set to:", screen.name);
      Logger.d("Bar", "  Position:", barPosition, "Floating:", barFloating);
      BarService.registerBar(screen.name);
      root._dbgName = "bar-" + screen.name;
      DebugService.registerRoot(root._dbgName, root);
    }
  }

  // Wait for screen to be set before loading bar content
  Loader {
    id: barContentLoader
    anchors.fill: parent
    active: {
      if (root.screen === null || root.screen === undefined) {
        return false;
      }

      return BarService.hasBarOnScreen(root.screen.name);
    }

    sourceComponent: Item {
      anchors.fill: parent

      // Bar container - Content
      Item {
        id: bar

        // Wheel scroll handling (empty bar area)
        property int barWheelAccumulatedDelta: 0
        property bool barWheelCooldown: false
        readonly property string barWheelAction: {
          return Settings.data.bar.mouseWheelAction || "none";
        }

        // Position and size the bar content based on orientation
        x: (root.barPosition === "right") ? (parent.width - root.barHeight) : 0
        y: (root.barPosition === "bottom") ? (parent.height - root.barHeight) : 0
        width: root.barIsVertical ? root.barHeight : parent.width
        height: root.barIsVertical ? parent.height : root.barHeight

        // Corner states for new unified background system
        // State -1: No radius (flat/square corner)
        // State 0: Normal (inner curve)
        // State 1: Horizontal inversion (outer curve on X-axis)
        // State 2: Vertical inversion (outer curve on Y-axis)
        readonly property int topLeftCornerState: {
          // Floating bar: always simple rounded corners
          if (barFloating)
            return 0;
          // Top bar: top corners against screen edge = no radius
          if (barPosition === "top")
            return -1;
          // Left bar: top-left against screen edge = no radius
          if (barPosition === "left")
            return -1;
          // Bottom/Right bar with outerCorners: inverted corner
          if (Settings.data.bar.outerCorners && (barPosition === "bottom" || barPosition === "right")) {
            return barIsVertical ? 1 : 2; // horizontal invert for vertical bars, vertical invert for horizontal
          }
          // No outerCorners = square
          return -1;
        }

        readonly property int topRightCornerState: {
          // Floating bar: always simple rounded corners
          if (barFloating)
            return 0;
          // Top bar: top corners against screen edge = no radius
          if (barPosition === "top")
            return -1;
          // Right bar: top-right against screen edge = no radius
          if (barPosition === "right")
            return -1;
          // Bottom/Left bar with outerCorners: inverted corner
          if (Settings.data.bar.outerCorners && (barPosition === "bottom" || barPosition === "left")) {
            return barIsVertical ? 1 : 2;
          }
          // No outerCorners = square
          return -1;
        }

        readonly property int bottomLeftCornerState: {
          // Floating bar: always simple rounded corners
          if (barFloating)
            return 0;
          // Bottom bar: bottom corners against screen edge = no radius
          if (barPosition === "bottom")
            return -1;
          // Left bar: bottom-left against screen edge = no radius
          if (barPosition === "left")
            return -1;
          // Top/Right bar with outerCorners: inverted corner
          if (Settings.data.bar.outerCorners && (barPosition === "top" || barPosition === "right")) {
            return barIsVertical ? 1 : 2;
          }
          // No outerCorners = square
          return -1;
        }

        readonly property int bottomRightCornerState: {
          // Floating bar: always simple rounded corners
          if (barFloating)
            return 0;
          // Bottom bar: bottom corners against screen edge = no radius
          if (barPosition === "bottom")
            return -1;
          // Right bar: bottom-right against screen edge = no radius
          if (barPosition === "right")
            return -1;
          // Top/Left bar with outerCorners: inverted corner
          if (Settings.data.bar.outerCorners && (barPosition === "top" || barPosition === "left")) {
            return barIsVertical ? 1 : 2;
          }
          // No outerCorners = square
          return -1;
        }

        function isPointOverWidget(xPos, yPos) {
          var widgets = BarService.getAllWidgetInstances(null, screen.name);
          for (var i = 0; i < widgets.length; i++) {
            var widget = widgets[i];
            if (!widget || !widget.visible || widget.widgetId === "Spacer") {
              continue;
            }
            var localPos = mapToItem(widget, xPos, yPos);

            if (root.barIsVertical) {
              if (localPos.y >= -Style.marginS && localPos.y <= widget.height + Style.marginS) {
                return true;
              }
            } else {
              if (localPos.x >= -Style.marginS && localPos.x <= widget.width + Style.marginS) {
                return true;
              }
            }
          }
          return false;
        }

        function switchWorkspaceByOffset(offset) {
          const workspaces = NosdCore.listModel("compositor.workspaces");
          if (!root.screen || workspaces.count === 0)
            return;

          // Bar 空白区滚轮锚定 bar 的物理屏幕，不跟随挂件的 followFocusedScreen
          // 显示偏好：那是 per-widget 设置（Workspace 挂件可各自配置），同一 bar
          // 的多个挂件实例可各持不同值，屏幕级交互没有单一真值可循；上游
          // a08ff3619 的 Bar 侧同样只按屏幕名匹配。
          var candidates = WorkspaceQuery.workspacesForScreen(workspaces, {
                                                                globalWorkspaces: false,
                                                                screenName: root.screen.name.toLowerCase(),
                                                                followFocusedScreen: false
                                                              });

          if (candidates.length <= 1)
            return;

          var current = -1;
          for (var j = 0; j < candidates.length; j++) {
            if (candidates[j].isFocused) {
              current = j;
              break;
            }
          }
          if (current < 0)
            current = 0;

          var next = current + offset;
          if (Settings.data.bar.mouseWheelWrap) {
            next = next % candidates.length;
            if (next < 0)
              next = candidates.length - 1;
          } else {
            if (next < 0 || next >= candidates.length)
              return;
          }

          if (next === current)
            return;
          const target = candidates[next];
          NosdCore.call("compositor.switch_workspace", {
                          id: target.id,
                          idx: target.idx,
                          name: target.name || "",
                          output: target.output || ""
                        });
        }

        function handleEmptyBarClick(action, followMouse, command, mouse) {
          if (action === "none")
            return;
          if (action === "controlCenter") {
            var controlCenterPanel = PanelService.getPanel("controlCenterPanel", screen);
            controlCenterPanel?.toggle();
            mouse.accepted = true;
          } else if (action === "settings") {
            SettingsPanelService.toggleHome(screen);
            mouse.accepted = true;
          } else if (action === "launcherPanel") {
            PanelService.toggleLauncher(screen);
            mouse.accepted = true;
          } else if (action === "command") {
            runCustomCommand(command);
            mouse.accepted = true;
          }
        }

        function runCustomCommand(command) {
          if (!command || command.trim() === "")
            return;

          const processString = "import QtQuick; import Quickshell.Io; Process { command: [\"sh\", \"-lc\", \"\"] }";

          try {
            const processObj = Qt.createQmlObject(processString, root, "BarCommandProcess_" + Date.now());
            processObj.command = ["sh", "-lc", command];

            processObj.exited.connect(function (exitCode) {
              if (exitCode !== 0) {
                ToastService.showError(I18n.tr("toast.custom-command-failed.title"), I18n.tr("toast.custom-command-failed.description", {
                                                                                               command: command,
                                                                                               code: exitCode
                                                                                             }));
              }
              processObj.destroy();
            });

            processObj.running = true;
          } catch (e) {
            Logger.e("Bar", "Failed to start custom command:", e);
            ToastService.showError(I18n.tr("toast.custom-command-failed.title"), I18n.tr("toast.custom-command-failed.description", {
                                                                                           command: command,
                                                                                           code: "start_error"
                                                                                         }));
          }
        }

        MouseArea {
          anchors.fill: parent
          acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
          // Keep enabled even when actions are "none" so we still swallow right/middle on
          // empty bar gaps. Otherwise Qt Quick's context-menu path can crash on Wayland
          // (QQuickDeliveryAgentPrivate::contextMenuTargets / mapToScene).
          enabled: true
          hoverEnabled: false
          preventStealing: true
          onClicked: mouse => {
                       if (mouse.button === Qt.LeftButton) {
                         if (bar.isPointOverWidget(mouse.x, mouse.y))
                         return;
                         // Left-click on an empty taskbar gap retracts the
                         // launcher (outside click, DESIGN §3.4).
                         if (LauncherState.anyOpen) {
                           LauncherState.close(null);
                           mouse.accepted = true;
                         }
                         return;
                       }
                       if (mouse.button === Qt.RightButton) {
                         if (bar.isPointOverWidget(mouse.x, mouse.y))
                         return;
                         // DDE: right-click on empty taskbar space opens the
                         // light dock settings menu (widget-level right-click
                         // actions are unchanged). In fashion mode this bar
                         // surface is the optional status bar, not the taskbar
                         // — it runs the configurable bar action instead.
                         if (root.efficientMode) {
                           DockSettingsMenu.openAtItemPoint(screen, bar, mouse.x, mouse.y);
                         } else {
                           bar.handleEmptyBarClick(Settings.data.bar.rightClickAction || "controlCenter", Settings.data.bar.rightClickFollowMouse, Settings.data.bar.rightClickCommand, mouse);
                         }
                         mouse.accepted = true;
                         return;
                       }
                       if (mouse.button === Qt.MiddleButton) {
                         if (bar.isPointOverWidget(mouse.x, mouse.y))
                         return;
                         bar.handleEmptyBarClick(Settings.data.bar.middleClickAction || "none", Settings.data.bar.middleClickFollowMouse, Settings.data.bar.middleClickCommand, mouse);
                         mouse.accepted = true;
                         return;
                       }
                     }
        }

        // Debounce timer for wheel interactions
        Timer {
          id: barWheelDebounce
          interval: 150
          repeat: false
          onTriggered: {
            bar.barWheelCooldown = false;
            bar.barWheelAccumulatedDelta = 0;
          }
        }

        // Scroll on empty bar area action
        WheelHandler {
          id: barWheelHandler
          target: bar
          acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
          enabled: bar.barWheelAction !== "none"

          onWheel: function (event) {
            if (bar.isPointOverWidget(event.x, event.y))
              return;

            var dy = event.angleDelta.y;
            var dx = event.angleDelta.x;
            var useDy = Math.abs(dy) >= Math.abs(dx);
            var delta = useDy ? dy : dx;
            var step = 120;

            if (bar.barWheelAction === "volume") {
              if (Settings.data.bar.reverseScroll)
                delta *= -1;

              bar.barWheelAccumulatedDelta += delta;
              if (bar.barWheelAccumulatedDelta >= step) {
                AudioService.increaseVolume();
                bar.barWheelAccumulatedDelta = 0;
                event.accepted = true;
              } else if (bar.barWheelAccumulatedDelta <= -step) {
                AudioService.decreaseVolume();
                bar.barWheelAccumulatedDelta = 0;
                event.accepted = true;
              }
              return;
            }

            if (bar.barWheelCooldown)
              return;

            bar.barWheelAccumulatedDelta += delta;
            if (Math.abs(bar.barWheelAccumulatedDelta) >= step) {
              var direction = bar.barWheelAccumulatedDelta > 0 ? -1 : 1;
              if (Settings.data.bar.reverseScroll)
                direction *= -1;
              if (bar.barWheelAction === "workspace") {
                bar.switchWorkspaceByOffset(direction);
              } else if (bar.barWheelAction === "content") {
                if (NosdCore.topic("compositor.state").data.isNiri === true)
                  NosdCore.call("compositor.scroll_workspace_content", {
                    direction: direction
                  });
              }
              bar.barWheelCooldown = true;
              barWheelDebounce.restart();
              bar.barWheelAccumulatedDelta = 0;
              event.accepted = true;
            }
          }
        }

        Loader {
          anchors.fill: parent
          sourceComponent: root.barIsVertical ? verticalBarComponent : horizontalBarComponent
        }
      }
    }
  }

  // For vertical bars
  Component {
    id: verticalBarComponent
    Item {
      anchors.fill: parent
      clip: true

      // Top edge hot corner - triggers first widget in left (top) section
      MouseArea {
        width: parent.width
        height: Style.marginS
        x: 0
        y: 0
        acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
        onClicked: function (mouse) {
          if (mouse.button !== Qt.LeftButton) {
            mouse.accepted = true;
            return;
          }
          root.triggerFirstWidgetInSection("left");
        }
      }

      // Bottom edge hot corner - triggers last widget in right (bottom) section
      MouseArea {
        width: parent.width
        height: Style.marginS
        x: 0
        anchors.bottom: parent.bottom
        acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
        onClicked: function (mouse) {
          if (mouse.button !== Qt.LeftButton) {
            mouse.accepted = true;
            return;
          }
          root.triggerLastWidgetInSection("right");
        }
      }

      // Calculate margin to center widgets vertically within the bar height
      readonly property real verticalBarMargin: Math.round((root.barHeight - root.capsuleHeight) / 2)

      // Top section (left widgets)
      ColumnLayout {
        id: verticalStartSection
        objectName: "leftSection"
        x: Style.pixelAlignCenter(parent.width, width)
        anchors.top: parent.top
        anchors.topMargin: verticalBarMargin + Settings.data.bar.contentPadding
        spacing: Settings.data.bar.widgetSpacing
        // Efficient mode: the section stretches to fill space up to the right
        // (bottom) section so the Taskbar widget can occupy the remainder.
        // Without a filling delegate the stretch must stay off (see
        // widgetFillsZone).
        height: (root.efficientMode && root.zoneHasFill(root.leftWidgetsModel)) ? Math.max(0, parent.height - verticalEndSection.height - (verticalBarMargin + Settings.data.bar.contentPadding) * 2) : implicitHeight

        Repeater {
          model: root.leftWidgetsModel
          delegate: BarWidgetLoader {
            // `wid` role as a required property — model.<role> binding reads
            // crash on wrapper capture (DESIGN §1.7); `id` can't be a
            // required prop name, so rows carry `wid`.
            required property string wid
            required property int index

            widgetId: wid || ""
            widgetScreen: root.screen
            widgetProps: ({
                            "widgetId": wid,
                            "section": "left",
                            "sectionWidgetIndex": index,
                            "sectionWidgetsCount": root.leftWidgetsModel.count
                          })
            Layout.alignment: Qt.AlignHCenter
            Layout.fillHeight: root.efficientMode && root.widgetFillsZone(wid)
          }
        }
      }

      // Center section (center widgets)
      ColumnLayout {
        objectName: "centerSection"
        x: Style.pixelAlignCenter(parent.width, width)
        anchors.verticalCenter: parent.verticalCenter
        spacing: Settings.data.bar.widgetSpacing

        Repeater {
          model: root.centerWidgetsModel
          delegate: BarWidgetLoader {
            // `wid` role as a required property — model.<role> binding reads
            // crash on wrapper capture (DESIGN §1.7); `id` can't be a
            // required prop name, so rows carry `wid`.
            required property string wid
            required property int index

            widgetId: wid || ""
            widgetScreen: root.screen
            widgetProps: ({
                            "widgetId": wid,
                            "section": "center",
                            "sectionWidgetIndex": index,
                            "sectionWidgetsCount": root.centerWidgetsModel.count,
                            // Same bound as the horizontal center zone, on the
                            // long axis: symmetric clearance around the bar
                            // midpoint (see Taskbar.zoneAvailable).
                            "zoneAvailable": Qt.binding(function () {
                              var mid = verticalStartSection.parent.height / 2;
                              return Math.max(0, 2 * Math.min(mid - (verticalStartSection.y + verticalStartSection.height), verticalEndSection.y - mid) - 2 * Settings.data.bar.widgetSpacing);
                            })
                          })
            Layout.alignment: Qt.AlignHCenter
          }
        }
      }

      // Bottom section (right widgets)
      ColumnLayout {
        id: verticalEndSection
        objectName: "rightSection"
        x: Style.pixelAlignCenter(parent.width, width)
        anchors.bottom: parent.bottom
        anchors.bottomMargin: verticalBarMargin + Settings.data.bar.contentPadding
        spacing: Settings.data.bar.widgetSpacing

        Repeater {
          model: root.rightWidgetsModel
          delegate: BarWidgetLoader {
            // `wid` role as a required property — model.<role> binding reads
            // crash on wrapper capture (DESIGN §1.7); `id` can't be a
            // required prop name, so rows carry `wid`.
            required property string wid
            required property int index

            widgetId: wid || ""
            widgetScreen: root.screen
            widgetProps: ({
                            "widgetId": wid,
                            "section": "right",
                            "sectionWidgetIndex": index,
                            "sectionWidgetsCount": root.rightWidgetsModel.count,
                            // Filling delegates here grow upwards from the
                            // bottom edge until the packed top cluster.
                            "zoneAvailable": Qt.binding(function () {
                              return Math.max(0, verticalStartSection.parent.height - (verticalBarMargin + Settings.data.bar.contentPadding) - (verticalStartSection.y + verticalStartSection.height) - Settings.data.bar.widgetSpacing);
                            })
                          })
            Layout.alignment: Qt.AlignHCenter
          }
        }
      }
    }
  }

  // For horizontal bars
  Component {
    id: horizontalBarComponent
    Item {
      anchors.fill: parent
      clip: true

      // Left edge hot corner - triggers first widget in left section
      MouseArea {
        width: Style.marginS
        height: parent.height
        x: 0
        y: 0
        acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
        onClicked: function (mouse) {
          if (mouse.button !== Qt.LeftButton) {
            mouse.accepted = true;
            return;
          }
          root.triggerFirstWidgetInSection("left");
        }
      }

      // Right edge hot corner - triggers last widget in right section
      MouseArea {
        width: Style.marginS
        height: parent.height
        anchors.right: parent.right
        y: 0
        acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
        onClicked: function (mouse) {
          if (mouse.button !== Qt.LeftButton) {
            mouse.accepted = true;
            return;
          }
          root.triggerLastWidgetInSection("right");
        }
      }

      // Calculate margin to center widgets horizontally within the bar height
      readonly property real horizontalBarMargin: Math.round((root.barHeight - root.capsuleHeight) / 2)

      // Left Section
      RowLayout {
        id: leftSection
        objectName: "leftSection"
        anchors.left: parent.left
        anchors.leftMargin: horizontalBarMargin + Settings.data.bar.contentPadding
        y: Style.pixelAlignCenter(parent.height, height)
        spacing: Settings.data.bar.widgetSpacing
        // Efficient mode: the section stretches to fill space up to the right
        // section so the Taskbar widget can occupy the remainder. Without a
        // filling delegate the stretch must stay off (see widgetFillsZone).
        width: (root.efficientMode && root.zoneHasFill(root.leftWidgetsModel)) ? Math.max(0, parent.width - rightSection.width - (horizontalBarMargin + Settings.data.bar.contentPadding) * 2) : implicitWidth

        Repeater {
          model: root.leftWidgetsModel
          delegate: BarWidgetLoader {
            // `wid` role as a required property — model.<role> binding reads
            // crash on wrapper capture (DESIGN §1.7); `id` can't be a
            // required prop name, so rows carry `wid`.
            required property string wid
            required property int index

            widgetId: wid || ""
            widgetScreen: root.screen
            widgetProps: ({
                            "widgetId": wid,
                            "section": "left",
                            "sectionWidgetIndex": index,
                            "sectionWidgetsCount": root.leftWidgetsModel.count
                          })
            Layout.alignment: Qt.AlignVCenter
            Layout.fillWidth: root.efficientMode && root.widgetFillsZone(wid)
          }
        }
      }

      // Center Section
      RowLayout {
        id: centerSection
        objectName: "centerSection"
        anchors.horizontalCenter: parent.horizontalCenter
        y: Style.pixelAlignCenter(parent.height, height)
        spacing: Settings.data.bar.widgetSpacing

        Repeater {
          model: root.centerWidgetsModel
          delegate: BarWidgetLoader {
            // `wid` role as a required property — model.<role> binding reads
            // crash on wrapper capture (DESIGN §1.7); `id` can't be a
            // required prop name, so rows carry `wid`.
            required property string wid
            required property int index

            widgetId: wid || ""
            widgetScreen: root.screen
            widgetProps: ({
                            "widgetId": wid,
                            "section": "center",
                            "sectionWidgetIndex": index,
                            "sectionWidgetsCount": root.centerWidgetsModel.count,
                            // The centered zone grows symmetrically around the
                            // bar midpoint until it meets the packed left/right
                            // clusters; filling delegates (Taskbar) get this as
                            // their overflow bound — their own width is implicit
                            // here and would feed a shrink-only loop (see
                            // Taskbar.zoneAvailable).
                            "zoneAvailable": Qt.binding(function () {
                              var mid = leftSection.parent.width / 2;
                              return Math.max(0, 2 * Math.min(mid - (leftSection.x + leftSection.width), rightSection.x - mid) - 2 * Settings.data.bar.widgetSpacing);
                            })
                          })
            Layout.alignment: Qt.AlignVCenter
          }
        }
      }

      // Right Section
      RowLayout {
        id: rightSection
        objectName: "rightSection"
        anchors.right: parent.right
        anchors.rightMargin: horizontalBarMargin + Settings.data.bar.contentPadding
        y: Style.pixelAlignCenter(parent.height, height)
        spacing: Settings.data.bar.widgetSpacing

        Repeater {
          model: root.rightWidgetsModel
          delegate: BarWidgetLoader {
            // `wid` role as a required property — model.<role> binding reads
            // crash on wrapper capture (DESIGN §1.7); `id` can't be a
            // required prop name, so rows carry `wid`.
            required property string wid
            required property int index

            widgetId: wid || ""
            widgetScreen: root.screen
            widgetProps: ({
                            "widgetId": wid,
                            "section": "right",
                            "sectionWidgetIndex": index,
                            "sectionWidgetsCount": root.rightWidgetsModel.count,
                            // Filling delegates here grow leftwards from the
                            // right edge until the packed left cluster.
                            "zoneAvailable": Qt.binding(function () {
                              return Math.max(0, leftSection.parent.width - (horizontalBarMargin + Settings.data.bar.contentPadding) - (leftSection.x + leftSection.width) - Settings.data.bar.widgetSpacing);
                            })
                          })
            Layout.alignment: Qt.AlignVCenter
          }
        }
      }
    }
  }
}
