pragma Singleton

import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons
import qs.Services.System
import qs.Services.Theming
import qs.Services.UI

/**
 * 主题模板生成的纯 UI 编排：收集启用的模板配置并交给 nosd-daemon 的
 * theme.render_templates 进程内渲染；不持有 Process / Timer / 外部子进程。
 */
Singleton {
  id: root

  signal colorsGenerated

  readonly property string appliedStatePath: Settings.cacheDir + "templates-applied.json"
  readonly property string dynamicConfigPath: Settings.cacheDir + "theming.dynamic.toml"
  readonly property string predefinedConfigPath: Settings.cacheDir + "theming.predefined.toml"

  readonly property var schemeTypes: [
    {
      "key": "tonal-spot",
      "name": "M3-Tonal Spot" // Do not translate
    },
    {
      "key": "content",
      "name": "M3-Content" // Do not translate
    },
    {
      "key": "fruit-salad",
      "name": "M3-Fruit Salad" // Do not translate
    },
    {
      "key": "rainbow",
      "name": "M3-Rainbow" // Do not translate
    },
    {
      "key": "monochrome",
      "name": "M3-Monochrome" // Do not translate
    },
    {
      "key": "vibrant",
      "name": I18n.tr("common.vibrant")
    },
    {
      "key": "faithful",
      "name": I18n.tr("common.faithful")
    },
    {
      "key": "dysfunctional",
      "name": I18n.tr("common.dysfunctional")
    },
    {
      "key": "muted",
      "name": I18n.tr("common.color-muted")
    }
  ]

  property bool _renderInFlight: false
  property var _queuedRequest: null

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (NosdCore.connected && !root._renderInFlight && root._queuedRequest)
        root._pump();
    }
  }

  function isTemplateEnabled(templateId) {
    const activeTemplates = Settings.data.templates.activeTemplates;
    if (!activeTemplates)
      return false;
    for (let i = 0; i < activeTemplates.length; i++) {
      if (activeTemplates[i].id === templateId && activeTemplates[i].enabled)
        return true;
    }
    return false;
  }

  function isInstalledForApply(id) {
    var entry = ThemeCatalog.findTemplate(id);
    if (!entry)
      return false;
    if (entry.systemTarget)
      return true;
    if (id === "discord" || id === "code")
      return true;
    if (ThemeCatalog.installedMap[id] !== undefined)
      return ThemeCatalog.installedMap[id];
    return true;
  }

  function escapeTomlString(value) {
    if (!value)
      return "";
    return value.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
  }

  function collectUndoEntries() {
    var result = {};
    ThemeCatalog.communityApps.forEach(app => {
      if (!isTemplateEnabled(app.id) || !isInstalledForApply(app.id))
        return;
      app.entries.forEach(entry => {
        if (!entry.undo_hook)
          return;
        const dir = `${Quickshell.shellDir}/Assets/Templates/community/${app.id}`;
        const cmd = entry.undo_hook.replace(/\{\{\s*config_dir\s*\}\}/g, dir);
        result[`community_${app.id}_${entry.key}`] = cmd;
      });
    });
    return result;
  }

  function addCommunityTheming(lines, mode) {
    ThemeCatalog.communityApps.forEach(app => {
      if (!isTemplateEnabled(app.id))
        return;
      if (!isInstalledForApply(app.id)) {
        Logger.d("ThemeUi", `community template ${app.id} skipped: app not installed`);
        return;
      }
      app.entries.forEach(entry => {
        const dir = `${Quickshell.shellDir}/Assets/Templates/community/${app.id}`;
        lines.push(`\n[templates.community_${app.id}_${entry.key}]`);
        if (entry.input) {
          lines.push(`input_path = "${escapeTomlString(dir + "/" + entry.input)}"`);
        } else if (entry.input_modes) {
          var parts = [];
          for (var m in entry.input_modes) {
            parts.push(`${m} = "${escapeTomlString(dir + "/" + entry.input_modes[m])}"`);
          }
          lines.push(`input_path_modes = { ${parts.join(", ")} }`);
        }
        const outputs = entry.outputs.map(o => `"${escapeTomlString(o)}"`).join(", ");
        if (entry.outputs.length === 1) {
          lines.push(`output_path = "${escapeTomlString(entry.outputs[0])}"`);
        } else {
          lines.push(`output_path = [${outputs}]`);
        }
        if (entry.requires_path) {
          lines.push(`requires_path = "${escapeTomlString(entry.requires_path)}"`);
        }
        if (entry.pre_hook) {
          lines.push(`pre_hook = "${escapeTomlString(entry.pre_hook)}"`);
        }
        if (entry.post_hook) {
          lines.push(`post_hook = "${escapeTomlString(entry.post_hook)}"`);
        }
      });
    });
  }

  function addWallpaperTheming(lines, mode) {
    const homeDir = Quickshell.env("HOME");
    lines.push("[templates.nosdshell]");
    lines.push('input_path = "' + Quickshell.shellDir + '/Assets/Templates/nosdshell.json"');
    lines.push('output_path = "' + Settings.configDir + 'colors.json"');

    ThemeCatalog.terminals.forEach(terminal => {
      if (isTemplateEnabled(terminal.id) && isInstalledForApply(terminal.id)) {
        lines.push(`\n[templates.${terminal.id}]`);
        lines.push(`input_path = "${Quickshell.shellDir}/Assets/Templates/${terminal.templatePath}"`);
        const outputPath = terminal.outputPath.replace("~", homeDir);
        lines.push(`output_path = "${outputPath}"`);
        const postHookEsc = escapeTomlString(terminal.postHook);
        lines.push(`post_hook = "${postHookEsc}"`);
      }
    });
  }

  function addApplicationTheming(lines, mode) {
    const homeDir = Quickshell.env("HOME");
    ThemeCatalog.applications.forEach(app => {
      if (app.id === "discord") {
        if (isTemplateEnabled("discord")) {
          const inputs = Array.isArray(app.input) ? app.input : [app.input];
          inputs.forEach((inputFile, idx) => {
            const themeSuffix = inputFile.replace(/^discord-/, "").replace(/\.css$/, "");
            app.clients.forEach(client => {
              if (isDiscordClientEnabled(client.name)) {
                lines.push(`\n[templates.discord_${themeSuffix}_${client.name}]`);
                lines.push(`input_path = "${Quickshell.shellDir}/Assets/Templates/${inputFile}"`);
                const outputFile = idx === 0 ? "nosdshell.theme.css" : `nosdshell-${themeSuffix}.theme.css`;
                const outputPath = client.path.replace("~", homeDir) + `/themes/${outputFile}`;
                lines.push(`output_path = "${outputPath}"`);
              }
            });
          });
        }
      } else if (app.id === "code") {
        if (isTemplateEnabled("code")) {
          app.clients.forEach(client => {
            var resolvedPaths = ThemeCatalog.resolvedCodeClientPaths(client.name);
            if (isCodeClientEnabled(client.name) && resolvedPaths.length > 0) {
              resolvedPaths.forEach((resolvedPath, pathIndex) => {
                var suffix = resolvedPaths.length > 1 ? `_${pathIndex}` : "";
                lines.push(`\n[templates.code_${client.name}${suffix}]`);
                lines.push(`input_path = "${Quickshell.shellDir}/Assets/Templates/${app.input}"`);
                lines.push(`output_path = "${resolvedPath}"`);
              });
            }
          });
        }
      } else {
        if (isTemplateEnabled(app.id) && isInstalledForApply(app.id)) {
          app.outputs.forEach((output, idx) => {
            lines.push(`\n[templates.${app.id}_${idx}]`);
            const inputFile = output.input || app.input;
            lines.push(`input_path = "${Quickshell.shellDir}/Assets/Templates/${inputFile}"`);
            const outputPath = output.path.replace("~", homeDir);
            lines.push(`output_path = "${outputPath}"`);
            if (app.postProcess && output.postProcess !== false) {
              const postHook = escapeTomlString(app.postProcess(mode));
              lines.push(`post_hook = "${postHook}"`);
            }
          });
        }
      }
    });
  }

  function buildThemeConfig() {
    var lines = [];
    var mode = Settings.data.colorSchemes.darkMode ? "dark" : "light";
    if (Settings.data.colorSchemes.useWallpaperColors) {
      addWallpaperTheming(lines, mode);
    }
    addApplicationTheming(lines, mode);
    addCommunityTheming(lines, mode);
    if (lines.length > 0)
      return ["[config]"].concat(lines).join("\n") + "\n";
    return "";
  }

  function buildPredefinedTemplateConfig(mode) {
    var lines = [];
    const homeDir = Quickshell.env("HOME");
    ThemeCatalog.terminals.forEach(terminal => {
      if (isTemplateEnabled(terminal.id) && isInstalledForApply(terminal.id)) {
        lines.push(`\n[templates.${terminal.id}]`);
        lines.push(`input_path = "${Quickshell.shellDir}/Assets/Templates/${terminal.predefinedTemplatePath}"`);
        const outputPath = terminal.outputPath.replace("~", homeDir);
        lines.push(`output_path = "${outputPath}"`);
        const postHookEsc = escapeTomlString(terminal.postHook);
        lines.push(`post_hook = "${postHookEsc}"`);
      }
    });
    addApplicationTheming(lines, mode);
    addCommunityTheming(lines, mode);
    if (lines.length > 0)
      return ["[config]"].concat(lines).join("\n") + "\n";
    return "";
  }

  function isDiscordClientEnabled(clientName) {
    for (var i = 0; i < ProgramCheckerService.availableDiscordClients.length; i++) {
      if (ProgramCheckerService.availableDiscordClients[i].name === clientName)
        return true;
    }
    return false;
  }

  function isCodeClientEnabled(clientName) {
    for (var i = 0; i < ProgramCheckerService.availableCodeClients.length; i++) {
      if (ProgramCheckerService.availableCodeClients[i].name === clientName)
        return true;
    }
    return false;
  }

  function getSchemeType() {
    const method = Settings.data.colorSchemes.generationMethod;
    const validKeys = root.schemeTypes.map(scheme => scheme.key);
    return validKeys.includes(method) ? method : "tonal-spot";
  }

  function accentOverrideHex() {
    if (!Colors.accentOverridden)
      return "";
    const c = Colors.mPrimary;
    const hex = "#" + Math.round(c.r * 255).toString(16).padStart(2, "0") + Math.round(c.g * 255).toString(16).padStart(2, "0") + Math.round(c.b * 255).toString(16).padStart(2, "0");
    return hex;
  }

  function _buildCommonArgs(mode) {
    const args = {
      "defaultMode": mode,
      "undoStatePath": appliedStatePath,
      "undoEntries": collectUndoEntries()
    };
    const accent = accentOverrideHex();
    if (accent)
      args.accentOverride = accent;
    if (Settings.data.templates.enableUserTheming)
      args.userConfigPath = Settings.configDir + "user-templates.toml";
    return args;
  }

  function _buildWallpaperArgs(req) {
    const content = buildThemeConfig();
    if (!content && !Settings.data.templates.enableUserTheming) {
      Logger.d("ThemeUi", "No application templates enabled for wallpaper colors");
      return null;
    }
    const args = _buildCommonArgs(req.mode);
    args.image = req.wallpaperPath;
    args.schemeType = getSchemeType();
    args.config = content;
    args.configPath = dynamicConfigPath;
    return args;
  }

  function _buildPredefinedArgs(req) {
    const tomlContent = buildPredefinedTemplateConfig(req.mode);
    if (!tomlContent && !Settings.data.templates.enableUserTheming) {
      Logger.d("ThemeUi", "No application templates enabled for predefined scheme");
      return null;
    }
    const args = _buildCommonArgs(req.mode);
    args.schemeJson = JSON.stringify(req.schemeData);
    args.schemeType = getSchemeType();
    args.config = tomlContent;
    args.configPath = predefinedConfigPath;
    if (req.wallpaperPath)
      args.image = req.wallpaperPath;
    return args;
  }

  function processWallpaperColors(wallpaperPath, mode) {
    Logger.d("ThemeUi", `processWallpaperColors called: path=${wallpaperPath}, mode=${mode}`);
    _enqueue({
      "kind": "wallpaper",
      "wallpaperPath": wallpaperPath,
      "mode": mode
    });
  }

  function processPredefinedScheme(schemeData, mode, wallpaperPath) {
    _enqueue({
      "kind": "predefined",
      "schemeData": schemeData,
      "mode": mode,
      "wallpaperPath": wallpaperPath || ""
    });
  }

  function _enqueue(req) {
    root._queuedRequest = req;
    if (!root._renderInFlight)
      _pump();
  }

  function _pump() {
    const req = root._queuedRequest;
    if (!req)
      return;
    root._queuedRequest = null;
    if (!NosdCore.connected) {
      Logger.w("ThemeUi", "daemon not connected; deferring theme render");
      root._queuedRequest = req;
      return;
    }
    const args = req.kind === "wallpaper" ? _buildWallpaperArgs(req) : _buildPredefinedArgs(req);
    if (!args) {
      if (root._queuedRequest) {
        _pump();
      } else {
        colorsGenerated();
      }
      return;
    }
    root._renderInFlight = true;
    NosdCore.call("theme.render_templates", args, function (ok, result, error) {
      root._renderInFlight = false;
      if (!ok) {
        Logger.w("ThemeUi", "render_templates failed: " + (error || "unknown error"));
        if (root._queuedRequest) {
          _pump();
          return;
        }
        return;
      }
      if (result && result.errorCount > 0) {
        const count = result.errorCount;
        Logger.w("ThemeUi", "Template render completed with " + count + " error(s)");
        ToastService.showWarning(I18n.tr("toast.theming-processor-failed.title"), count + " template error(s)");
      }
      if (result && result.undoFailed > 0)
        Logger.w("ThemeUi", "undo hooks failed: " + result.undoFailed);
      if (root._queuedRequest) {
        _pump();
      } else {
        root.colorsGenerated();
      }
    });
  }
}
