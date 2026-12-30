import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Theming
import qs.Services.UI
import qs.Widgets

// 模板选择页（配色方案 → 模板）。上游社区目录接入后支持的应用过百，
// 一屏平铺不可用，所以按应用是否安装分两块：已安装的模板常显成格，
// 未安装但支持的收进一个默认折叠的展开组（DESIGN §3.5.4 的"不折叠"
// 规则在这里被覆盖：这不是藏配置项，而是把一张 100+ 项的清单按
// 可用性分层，否则清单本身不可用）。安装判定走 PATH 里的可执行文件，
// 无二进制的对象回落到 home 相对路径（ThemeCatalog 的探测）。
ColumnLayout {
  id: root
  spacing: 0
  Layout.fillWidth: true

  // Helper to format path description
  function getDesc(fallbackPath) {
    return I18n.tr("panels.color-scheme.templates-write-path", {
                     "filepath": fallbackPath
                   });
  }

  function communityTooltip(app) {
    var paths = [];
    for (var i = 0; i < app.entries.length; i++) {
      for (var j = 0; j < app.entries[i].outputs.length; j++) {
        paths.push(app.entries[i].outputs[j]);
      }
    }
    return getDesc(paths.join("\n"));
  }

  // Build a combined list of all available templates from ThemeCatalog, sorted alphabetically
  readonly property var allTemplates: {
    var templates = [];

    // Add terminals with category "terminal"
    for (var i = 0; i < ThemeCatalog.terminals.length; i++) {
      var t = ThemeCatalog.terminals[i];
      templates.push({
                       "id": t.id,
                       "name": t.name,
                       "category": "terminal",
                       "tooltip": getDesc(t.outputPath)
                     });
    }

    // Add applications
    for (var j = 0; j < ThemeCatalog.applications.length; j++) {
      var app = ThemeCatalog.applications[j];
      var path = "";

      // Determine path to show
      if (app.outputs && app.outputs.length > 0) {
        var paths = [];
        for (var k = 0; k < app.outputs.length; k++) {
          paths.push(app.outputs[k].path);
        }
        path = paths.join("\n");
      } else if (app.clients && app.clients.length > 0) {
        var validClients = [];
        for (var k = 0; k < app.clients.length; k++) {
          var client = app.clients[k];
          var include = true;

          if (app.id === "discord") {
            include = ThemeUi.isDiscordClientEnabled(client.name);
          } else if (app.id === "code") {
            // For code clients, resolve all theme paths dynamically (version-independent)
            if (ThemeUi.isCodeClientEnabled(client.name)) {
              var resolvedPaths = ThemeCatalog.resolvedCodeClientPaths(client.name);
              for (var p = 0; p < resolvedPaths.length; p++) {
                validClients.push(resolvedPaths[p]);
              }
            }
            continue;
          }

          if (include) {
            if (client.path)
              validClients.push(client.path);
          }
        }

        if (validClients.length > 0) {
          path = validClients.join("\n");
        } else {
          path = I18n.tr("panels.color-scheme.templates-none-detected");
        }
      }

      templates.push({
                       "id": app.id,
                       "name": app.name,
                       "category": app.category || "misc",
                       "tooltip": getDesc(path)
                     });
    }

    // Community templates (vendored upstream catalog)
    for (var c = 0; c < ThemeCatalog.communityApps.length; c++) {
      var capp = ThemeCatalog.communityApps[c];
      templates.push({
                       "id": capp.id,
                       "name": capp.name,
                       "category": capp.category || "misc",
                       "tooltip": communityTooltip(capp)
                     });
    }

    // Sort alphabetically by name
    templates.sort((a, b) => a.name.localeCompare(b.name));

    return templates;
  }

  // Category filter
  property string selectedCategory: ""

  // Build available categories dynamically
  readonly property var availableCategories: {
    var cats = {};
    for (var i = 0; i < allTemplates.length; i++) {
      cats[allTemplates[i].category] = true;
    }
    return Object.keys(cats).sort();
  }

  // Filter toggle
  property bool showOnlyActive: false

  // 未安装区的展开状态：默认收起（用户要求），搜索时强制展开视角失效——
  // 搜索结果是平铺的，不分区。
  property bool notInstalledExpanded: false

  // Filtered templates based on category, search, and toggle
  property string searchText: ""
  readonly property var filteredTemplates: {
    var result = allTemplates;

    // Filter by category first (unless searching)
    if (selectedCategory !== "" && searchText.trim() === "") {
      result = result.filter(t => t.category === selectedCategory);
    }

    // Search overrides category filter
    if (searchText.trim() !== "") {
      var query = searchText.toLowerCase().trim();
      result = result.filter(t => t.name.toLowerCase().includes(query));
    }

    // Filter by active if enabled (and not searching)
    if (showOnlyActive && searchText.trim() === "") {
      result = result.filter(t => isTemplateActive(t.id));
    }

    return result;
  }

  readonly property bool searching: searchText.trim() !== ""

  readonly property var installedTemplates: filteredTemplates.filter(t => ThemeCatalog.isInstalled(t.id))
  readonly property var notInstalledTemplates: filteredTemplates.filter(t => !ThemeCatalog.isInstalled(t.id))

  // Check if a template is active
  function isTemplateActive(templateId) {
    for (var i = 0; i < Settings.data.templates.activeTemplates.length; i++) {
      if (Settings.data.templates.activeTemplates[i].id === templateId) {
        return true;
      }
    }
    return false;
  }

  // Toggle a template on/off
  function toggleTemplate(templateId) {
    var current = Settings.data.templates.activeTemplates.slice();
    var existingIndex = -1;

    for (var i = 0; i < current.length; i++) {
      if (current[i].id === templateId) {
        existingIndex = i;
        break;
      }
    }

    if (existingIndex >= 0) {
      // Remove it
      current.splice(existingIndex, 1);
    } else {
      // Add it
      current.push({
                     "id": templateId,
                     "enabled": true
                   });
    }

    Settings.data.templates.activeTemplates = current;
    AppThemeService.generate();

    // Clear search context on interaction to return to filtered view
    if (searchText !== "") {
      searchText = "";
    }
  }

  // Category filter
  NTagFilter {
    Layout.fillWidth: true
    tags: root.availableCategories
    selectedTag: root.selectedCategory
    onSelectedTagChanged: root.selectedCategory = selectedTag
    label: I18n.tr("panels.color-scheme.templates-filter-label")
    formatTag: function (tag) {
      if (tag === "")
        return I18n.tr("launcher.categories.all");
      const key = "panels.color-scheme.templates-category-" + tag;
      const translated = I18n.tr(key);
      return translated !== key ? translated : tag;
    }
  }

  ColumnLayout {
    Layout.fillWidth: true
    Layout.topMargin: Style.marginM
    spacing: Style.marginS

    // Search/filter toolbar above the list
    RowLayout {
      Layout.fillWidth: true
      spacing: Style.marginS

      NTextInput {
        Layout.fillWidth: true
        placeholderText: I18n.tr("placeholders.search")
        text: root.searchText
        onTextChanged: root.searchText = text
      }

      NIconButton {
        icon: "filter"
        tooltipText: root.showOnlyActive ? I18n.tr("actions.show-all") : I18n.tr("actions.show-active-only")

        colorBg: root.showOnlyActive ? Colors.accent : Colors.overlay("strong")
        colorFg: root.showOnlyActive ? Colors.onPrimary : Colors.onShell

        onClicked: root.showOnlyActive = !root.showOnlyActive
      }

      // 重新探测已安装的应用（装完新软件不用重启 shell）
      NIconButton {
        icon: "refresh"
        tooltipText: I18n.tr("panels.color-scheme.templates-refresh-detect")
        colorBg: Colors.overlay("strong")
        colorFg: Colors.onShell
        onClicked: ThemeCatalog.refreshInstalled()
      }
    }

    // 搜索时平铺，不分区；否则先「已安装」后「未安装（默认收起）」
    TemplateGrid {
      visible: root.searching || root.showOnlyActive
      items: root.filteredTemplates
      bounded: true
    }

    NHeader {
      Layout.fillWidth: true
      visible: !root.searching && !root.showOnlyActive
      label: I18n.tr("panels.color-scheme.templates-section-installed")
    }

    TemplateGrid {
      visible: !root.searching && !root.showOnlyActive && root.installedTemplates.length > 0
      objectName: "templatesInstalledGrid"
      items: root.installedTemplates
    }

    NDccGap {
      Layout.fillWidth: true
      visible: !root.searching && !root.showOnlyActive && root.notInstalledTemplates.length > 0
    }

    // 未安装但支持：整组收在一个 chevron 头行后面，默认折叠。
    // 头行借 SettingsGroup 的行形态（见文件头注释的设计例外说明）。
    ColumnLayout {
      Layout.fillWidth: true
      visible: !root.searching && !root.showOnlyActive && root.notInstalledTemplates.length > 0
      spacing: Style.marginS

      Rectangle {
        id: notInstalledHeader
        objectName: "templatesNotInstalledHeader"
        Layout.fillWidth: true
        implicitHeight: Style.settingsRowHeight
        radius: Style.radiusRow
        color: headArea.containsMouse ? Colors.overlay("hover") : Colors.overlay("strong")

        RowLayout {
          anchors.fill: parent
          anchors.leftMargin: Style.settingsRowPaddingH
          anchors.rightMargin: Style.settingsRowPaddingH
          spacing: Style.marginS

          NIcon {
            icon: "chevron-right"
            pointSize: Style.fontSizeL
            color: Colors.onShellSecondary
            rotation: root.notInstalledExpanded ? 90 : 0
            Behavior on rotation {
              NAnim {
                duration: Style.motionExpand
                curve: "expand"
              }
            }
          }

          NText {
            text: I18n.tr("panels.color-scheme.templates-section-not-installed")
            pointSize: Style.fontSizeM
            font.weight: Style.fontWeightSemiBold
            color: Colors.onShell
            Layout.fillWidth: true
          }

          NText {
            text: root.notInstalledTemplates.length.toString()
            pointSize: Style.fontSizeS
            color: Colors.onShellTertiary
          }
        }

        MouseArea {
          id: headArea
          anchors.fill: parent
          cursorShape: Qt.PointingHandCursor
          hoverEnabled: true
          onClicked: root.notInstalledExpanded = !root.notInstalledExpanded
        }
      }

      TemplateGrid {
        visible: root.notInstalledExpanded
        objectName: "templatesNotInstalledGrid"
        items: root.notInstalledTemplates
        dimmed: true
        bounded: true
      }
    }

    // No results message
    NText {
      visible: filteredTemplates.length === 0 && searchText.trim() !== ""
      text: I18n.tr("common.no-results")
      color: Colors.onShellTertiary
    }
  }

  // 模板格：虚拟化网格。已安装/未安装两个区共用；未安装区降不透明度。
  component TemplateGrid: GridView {
    id: templateGrid
    property var items: []
    property bool dimmed: false
    // 百项级清单启用受限视口 + 内部滚动虚拟化；常显小列表保持整页滚动零回归。
    property bool bounded: false
    readonly property int gap: Style.marginXS
    readonly property int columns: Math.max(2, Math.floor(width / (170 * Style.uiScaleRatio)))

    Layout.fillWidth: true
    Layout.preferredHeight: bounded ? Math.min(contentHeight, Style.settingsListHeight * 2) : contentHeight
    clip: true
    cellWidth: Math.max(1, width / columns)
    cellHeight: Style.settingsRowHeight + gap
    cacheBuffer: Math.round(320 * Style.uiScaleRatio)
    boundsBehavior: Flickable.StopAtBounds
    interactive: bounded && contentHeight > height
    model: items

    ScrollBar.vertical: ScrollBar {
      id: templateScrollBar
      parent: templateGrid
      x: templateGrid.mirrored ? 0 : templateGrid.width - width
      y: 0
      height: templateGrid.height
      policy: ScrollBar.AsNeeded
      interactive: templateGrid.contentHeight > templateGrid.height

      contentItem: Rectangle {
        implicitWidth: Style.scrollbarHandleWidth
        implicitHeight: Style.scrollbarHandleMinSize
        radius: Style.radiusMicro
        color: templateScrollBar.pressed ? Colors.overlay("press") : templateScrollBar.hovered ? Colors.overlay("checked") : Colors.overlay("indicator")
        opacity: templateScrollBar.policy === ScrollBar.AlwaysOn ? 1.0 : templateGrid.contentHeight > templateGrid.height ? ((Settings.data.ui.scrollbarAlwaysVisible || templateScrollBar.active || templateScrollBar.hovered) ? 1.0 : 0.0) : 0.0

        Behavior on opacity {
          NAnim {
            duration: Style.motionPointer
            curve: "swift"
          }
        }
      }

      background: Rectangle {
        implicitWidth: Style.scrollbarHandleWidth
        implicitHeight: Style.scrollbarHandleMinSize
        color: "transparent"
        opacity: templateScrollBar.policy === ScrollBar.AlwaysOn ? 0.3 : templateGrid.contentHeight > templateGrid.height ? ((Settings.data.ui.scrollbarAlwaysVisible || templateScrollBar.active || templateScrollBar.hovered) ? 0.3 : 0.0) : 0.0
        radius: Style.radiusMicro / 2

        Behavior on opacity {
          NAnim {
            duration: Style.motionPointer
            curve: "swift"
          }
        }
      }
    }

    delegate: Rectangle {
      id: templateCell
      required property int index
      required property var modelData
      readonly property bool isActive: root.isTemplateActive(modelData.id)
      width: templateGrid.cellWidth - templateGrid.gap
      height: templateGrid.cellHeight - templateGrid.gap
      opacity: templateGrid.dimmed ? 0.55 : 1.0 // nosd:raw-ok 未安装区的降档是固定的视觉语义，不是交互态
      radius: Style.radiusItem
      color: cellHover.hovered ? Colors.overlay("checked") : Colors.overlay("strong")

      RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Style.settingsRowPaddingH
        anchors.rightMargin: Style.settingsRowPaddingH
        spacing: Style.marginS

        NText {
          text: templateCell.modelData.name
          pointSize: Style.fontSizeS
          color: Colors.onShell
          elide: Text.ElideRight
          Layout.fillWidth: true
        }

        NIcon {
          icon: "check"
          pointSize: Style.fontSizeL
          color: Colors.accent
          visible: templateCell.isActive
        }
      }

      HoverHandler {
        id: cellHover
        onHoveredChanged: {
          if (hovered && templateCell.modelData.tooltip) {
            TooltipService.show(templateCell, templateCell.modelData.tooltip, "bottom");
          } else {
            TooltipService.hide();
          }
        }
      }

      MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: root.toggleTemplate(templateCell.modelData.id)
      }
    }
  }

  // User templates checkbox

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
  }
  // SettingsGroup 2: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true
    NCheckbox {
      label: I18n.tr("panels.color-scheme.templates-misc-user-templates-label")
      checked: Settings.data.templates.enableUserTheming
      onToggled: checked => {
        Settings.data.templates.enableUserTheming = checked;
        if (checked) {
          ThemeCatalog.writeUserTemplatesToml();
        }
        AppThemeService.generate();
      }
    }
  }
}
