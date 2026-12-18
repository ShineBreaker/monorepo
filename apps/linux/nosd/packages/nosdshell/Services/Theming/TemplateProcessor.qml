pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io

import qs.Commons
import qs.Services.System
import qs.Services.Theming
import qs.Services.UI

Singleton {
  id: root

  // Signal emitted when color generation completes successfully (for wallpaper-based theming)
  signal colorsGenerated

  // ------------------------------------------------------------------
  // 安装门控与 undo hook
  //
  // 渲染只给「已安装」的应用写配置（systemTarget 永远算已安装；探测
  // 还没跑完时按已安装处理，保持探测引入前的行为）。 undo_hook 是
  // 上游社区模板的撤销机制：关闭模板时执行它，把 post_hook 写进应用
  // 配置的 include/选择行撤掉。每次生成把「启用且已安装且带 undo_hook」
  // 的快照写到 cacheDir/templates-applied.json，下一次生成 diff 出
  // 被关掉的条目执行 undo；失败的条目留在快照里下次重试。
  // ------------------------------------------------------------------

  readonly property string appliedStatePath: Settings.cacheDir + "templates-applied.json"
  property var appliedState: null // null = 尚未加载；{} = 已加载为空

  function isInstalledForApply(id) {
    var entry = TemplateRegistry.findTemplate(id);
    if (!entry)
      return false;
    if (entry.systemTarget)
      return true;
    if (id === "discord" || id === "code" || id === "emacs")
      return true; // 客户端制探测在各自的 emission 分支里处理
    if (TemplateRegistry.installedMap[id] !== undefined)
      return TemplateRegistry.installedMap[id];
    return true; // 探测未完成：不挡
  }

  FileView {
    id: appliedStateFile
    path: Settings.directoriesCreated ? root.appliedStatePath : undefined
    printErrors: false
    watchChanges: false
    onLoaded: {
      try {
        root.appliedState = JSON.parse(text());
      } catch (e) {
        root.appliedState = ({});
      }
    }
    onLoadFailed: function (error) {
      root.appliedState = ({});
    }
    onPathChanged: {
      if (path !== undefined)
        reload();
    }
  }

  // 当前应渲染的社区/内置 undo 条目集合：{ templateKey: undoCommand }
  // templateKey 与 TOML 里的 [templates.<key>] 同名。
  function collectUndoEntries() {
    var result = {};
    const homeDir = Quickshell.env("HOME");
    TemplateRegistry.communityApps.forEach(app => {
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

  // 生成成功后（generateProcess exit 0）由 onExited 调用：
  // diff 出上次启用、这次不再渲染的条目，逐个跑 undo hook，
  // 然后把新快照写盘。失败的 undo 保留在快照里下次生成时重试
  // （与上游语义一致）。
  function runUndoHooks() {
    const current = collectUndoEntries();
    const prev = root.appliedState || {};
    var pending = [];
    for (var key in prev) {
      if (!(key in current)) {
        pending.push({
                       "key": key,
                       "cmd": prev[key]
                     });
      }
    }
    if (pending.length === 0) {
      writeAppliedState(current);
      return;
    }
    var script = "";
    pending.forEach(p => {
      // 每条 undo 独立执行；失败的 key 回显出来，留在快照里重试
      script += `( ${p.cmd.replace(/'/g, "'\\''")} ) || echo 'UNDO_FAILED:${p.key}'\n`;
    });
    undoProcess.pendingNext = current;
    undoProcess.command = ["sh", "-c", script];
    undoProcess.running = true;
  }

  Process {
    id: undoProcess
    running: false
    property var pendingNext: ({})
    stdout: StdioCollector {}
    stderr: StdioCollector {}
    onExited: function (exitCode) {
      var next = pendingNext;
      var out = stdout.text || "";
      out.split("\n").forEach(line => {
        if (line.indexOf("UNDO_FAILED:") === 0) {
          var key = line.substring("UNDO_FAILED:".length).trim();
          if (key && root.appliedState && root.appliedState[key]) {
            next[key] = root.appliedState[key];
            Logger.w("TemplateProcessor", "undo hook failed, will retry:", key);
          }
        }
      });
      root.writeAppliedState(next);
    }
  }

  function writeAppliedState(state) {
    root.appliedState = state;
    const pathEsc = root.appliedStatePath.replace(/'/g, "'\\''");
    const dirEsc = Settings.cacheDir.replace(/'/g, "'\\''");
    const delimiter = "APPLIED_EOF_" + Math.random().toString(36).substr(2, 9);
    var script = `mkdir -p '${dirEsc}' && cat > '${pathEsc}' << '${delimiter}'\n`;
    script += JSON.stringify(state, null, 1) + "\n";
    script += `${delimiter}\n`;
    writeStateProcess.command = ["sh", "-c", script];
    writeStateProcess.running = true;
  }

  Process {
    id: writeStateProcess
    running: false
  }

  readonly property string dynamicConfigPath: Settings.cacheDir + "theming.dynamic.toml"

  // Debounce state for wallpaper processing
  property var pendingWallpaperRequest: null
  property var pendingPredefinedRequest: null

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
    },
  ]

  // Check if a template is enabled in the activeTemplates array
  function isTemplateEnabled(templateId) {
    const activeTemplates = Settings.data.templates.activeTemplates;
    if (!activeTemplates)
      return false;
    for (let i = 0; i < activeTemplates.length; i++) {
      if (activeTemplates[i].id === templateId && activeTemplates[i].enabled) {
        return true;
      }
    }
    return false;
  }

  function escapeTomlString(value) {
    if (!value)
      return "";
    return value.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
  }

  // ------------------------------------------------------------------
  // 社区模板发射：catalog-community.json 里的条目直接翻译成模板 TOML。
  // 与内置条目不同，社区模板的 output_path 保留 $XDG_* 变量原样下发，
  // 由 nosd-theme 渲染器在运行时展开（比 QML 侧展开更贴近用户真实环境）。
  // ------------------------------------------------------------------
  function addCommunityTheming(lines, mode) {
    TemplateRegistry.communityApps.forEach(app => {
      if (!isTemplateEnabled(app.id))
        return;
      if (!isInstalledForApply(app.id)) {
        Logger.d("TemplateProcessor", `community template ${app.id} skipped: app not installed`);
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
        // undo_hook 不进渲染配置：它只在模板被关闭时执行，
        // 由 runUndoHooks 按 templates-applied.json 的 diff 驱动。
      });
    });
  }

  /**
  * Process wallpaper colors using internal themer
  * Dual-path architecture (wallpaper generation)
  * Uses debouncing to prevent spawning multiple processes when spamming wallpaper changes
  */
  function processWallpaperColors(wallpaperPath, mode) {
    Logger.d("TemplateProcessor", `processWallpaperColors called: path=${wallpaperPath}, mode=${mode}`);
    pendingWallpaperRequest = {
      wallpaperPath: wallpaperPath,
      mode: mode
    };
    pendingPredefinedRequest = null;
    debounceTimer.restart();
  }

  function executeWallpaperColors(wallpaperPath, mode) {
    Logger.d("TemplateProcessor", `executeWallpaperColors: path=${wallpaperPath}, mode=${mode}`);
    if (TemplateRegistry.themeBin === "") {
      Logger.w("TemplateProcessor", "nosd-theme unavailable; skipping wallpaper processing");
      return;
    }
    const content = buildThemeConfig();
    if (!content && !Settings.data.templates.enableUserTheming) {
      Logger.d("TemplateProcessor", "executeWallpaperColors: no config content and no user theming, aborting");
      return;
    }
    const script = buildGenerationScript(content, wallpaperPath, mode);

    generateProcess.command = ["sh", "-c", script];
    generateProcess.running = true;
  }

  readonly property string schemeJsonPath: Settings.cacheDir + "predefined-scheme.json"
  readonly property string predefinedConfigPath: Settings.cacheDir + "theming.predefined.toml"

  /**
  * Process predefined color scheme using Python template processor
  * Uses --scheme flag to expand 14-color scheme to full 48-color palette
  * Uses debouncing to prevent spawning multiple processes when spamming scheme changes
  */
  function processPredefinedScheme(schemeData, mode, wallpaperPath) {
    pendingPredefinedRequest = {
      schemeData: schemeData,
      mode: mode,
      wallpaperPath: wallpaperPath || ""
    };
    pendingWallpaperRequest = null;
    debounceTimer.restart();
  }

  function accentOverrideArg() {
    if (!Colors.accentOverridden)
      return "";
    const c = Colors.mPrimary;
    const hex = "#" + Math.round(c.r * 255).toString(16).padStart(2, "0") + Math.round(c.g * 255).toString(16).padStart(2, "0") + Math.round(c.b * 255).toString(16).padStart(2, "0");
    return ` --accent-override '${hex}'`;
  }

  function executePredefinedScheme(schemeData, mode, wallpaperPath) {
    if (TemplateRegistry.themeBin === "") {
      Logger.w("TemplateProcessor", "nosd-theme unavailable; skipping predefined scheme");
      return;
    }
    // 1. Build TOML config for application templates (including terminals)
    const tomlContent = buildPredefinedTemplateConfig(mode);
    if (!tomlContent && !Settings.data.templates.enableUserTheming) {
      Logger.d("TemplateProcessor", "No application templates enabled for predefined scheme");
      return;
    }

    // 3. Build script to write files and run Python
    const schemeJsonPathEsc = schemeJsonPath.replace(/'/g, "'\\''");

    let script = "";

    // Write scheme JSON (needed by both built-in and user templates)
    const schemeDelimiter = "SCHEME_JSON_EOF_" + Math.random().toString(36).substr(2, 9);
    script += `cat > '${schemeJsonPathEsc}' << '${schemeDelimiter}'\n`;
    script += JSON.stringify(schemeData, null, 2) + "\n";
    script += `${schemeDelimiter}\n`;

    // Run built-in template processor only if there are templates configured
    if (tomlContent) {
      const configPathEsc = predefinedConfigPath.replace(/'/g, "'\\''");
      const tomlDelimiter = "TOML_CONFIG_EOF_" + Math.random().toString(36).substr(2, 9);

      // Write TOML config
      script += `cat > '${configPathEsc}' << '${tomlDelimiter}'\n`;
      script += tomlContent + "\n";
      script += `${tomlDelimiter}\n`;

      // Run the nosd-theme template processor with --scheme flag
      // Don't pass --mode so templates get both dark and light colors (e.g., zed.json needs both)
      // Pass --default-mode so "default" in templates resolves to the current theme mode
      // Pass wallpaper as positional arg so image_path is available in templates (no extraction occurs when --scheme is used)
      const wpArg = wallpaperPath ? `'${wallpaperPath.replace(/'/g, "'\\''")}'` : "";
      script += `${TemplateRegistry.themeProcessorCmd()} ${wpArg} --scheme '${schemeJsonPathEsc}' --config '${configPathEsc}' --default-mode ${mode}${accentOverrideArg()}\n`;
    }

    // Add user templates if enabled
    script += buildUserTemplateCommandForPredefined(schemeData, mode, wallpaperPath);

    generateProcess.command = ["sh", "-c", script];
    generateProcess.running = true;
  }

  /**
  * Build TOML config for predefined scheme templates (excludes terminal themes)
  */
  function buildPredefinedTemplateConfig(mode) {
    var lines = [];
    const homeDir = Quickshell.env("HOME");

    // Add terminal templates
    TemplateRegistry.terminals.forEach(terminal => {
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

    if (lines.length > 0) {
      return ["[config]"].concat(lines).join("\n") + "\n";
    }
    return "";
  }

  // ================================================================================
  // WALLPAPER-BASED GENERATION
  // ================================================================================
  function buildThemeConfig() {
    var lines = [];
    var mode = Settings.data.colorSchemes.darkMode ? "dark" : "light";

    if (Settings.data.colorSchemes.useWallpaperColors) {
      addWallpaperTheming(lines, mode);
    }

    addApplicationTheming(lines, mode);
    addCommunityTheming(lines, mode);

    if (lines.length > 0) {
      return ["[config]"].concat(lines).join("\n") + "\n";
    }
    return "";
  }

  function addWallpaperTheming(lines, mode) {
    const homeDir = Quickshell.env("HOME");
    // nosDshell colors JSON
    lines.push("[templates.nosdshell]");
    lines.push('input_path = "' + Quickshell.shellDir + '/Assets/Templates/nosdshell.json"');
    lines.push('output_path = "' + Settings.configDir + 'colors.json"');

    // Terminal templates
    TemplateRegistry.terminals.forEach(terminal => {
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
    TemplateRegistry.applications.forEach(app => {
      if (app.id === "discord") {
        // Handle Discord clients specially - multiple CSS themes
        if (isTemplateEnabled("discord")) {
          const inputs = Array.isArray(app.input) ? app.input : [app.input];
          inputs.forEach((inputFile, idx) => {
            // Derive theme suffix from input filename: discord-midnight.css → midnight
            const themeSuffix = inputFile.replace(/^discord-/, "").replace(/\.css$/, "");
            app.clients.forEach(client => {
              if (isDiscordClientEnabled(client.name)) {
                lines.push(`\n[templates.discord_${themeSuffix}_${client.name}]`);
                lines.push(`input_path = "${Quickshell.shellDir}/Assets/Templates/${inputFile}"`);
                // First input uses legacy name for backward compatibility
                const outputFile = idx === 0 ? "nosdshell.theme.css" : `nosdshell-${themeSuffix}.theme.css`;
                const outputPath = client.path.replace("~", homeDir) + `/themes/${outputFile}`;
                lines.push(`output_path = "${outputPath}"`);
              }
            });
          });
        }
      } else if (app.id === "code") {
        // Handle Code clients specially
        if (isTemplateEnabled("code")) {
          app.clients.forEach(client => {
            // Check if this specific client is detected
            var resolvedPaths = TemplateRegistry.resolvedCodeClientPaths(client.name);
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
      } else if (app.id === "emacs") {
        if (isTemplateEnabled("emacs")) {
          ProgramCheckerService.availableEmacsClients.forEach(client => {
            lines.push(`\n[templates.emacs_${client.name}]`);
            lines.push(`input_path = "${Quickshell.shellDir}/Assets/Templates/${app.input}"`);
            const expandedPath = client.path.replace("~", homeDir) + "/themes/nosdshell-theme.el";
            lines.push(`output_path = "${expandedPath}"`);
            if (app.postProcess) {
              const postHook = escapeTomlString(app.postProcess(mode));
              lines.push(`post_hook = "${postHook}"`);
            }
          });
        }
      } else {
        // Handle regular apps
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

  function isDiscordClientEnabled(clientName) {
    // Check ProgramCheckerService to see if client is detected
    for (var i = 0; i < ProgramCheckerService.availableDiscordClients.length; i++) {
      if (ProgramCheckerService.availableDiscordClients[i].name === clientName) {
        return true;
      }
    }
    return false;
  }

  function isCodeClientEnabled(clientName) {
    // Check ProgramCheckerService to see if client is detected
    for (var i = 0; i < ProgramCheckerService.availableCodeClients.length; i++) {
      if (ProgramCheckerService.availableCodeClients[i].name === clientName) {
        return true;
      }
    }
    return false;
  }

  // Get scheme type, defaulting to tonal-spot if not a recognized value
  function getSchemeType() {
    const method = Settings.data.colorSchemes.generationMethod;
    const validKeys = root.schemeTypes.map(scheme => scheme.key);
    return validKeys.includes(method) ? method : "tonal-spot";
  }

  function buildGenerationScript(content, wallpaper, mode) {
    const pathEsc = dynamicConfigPath.replace(/'/g, "'\\''");
    const wpDelimiter = "WALLPAPER_PATH_EOF_" + Math.random().toString(36).substr(2, 9);

    // Use heredoc for wallpaper path to avoid all escaping issues
    let script = `NOSD_WP_PATH=$(cat << '${wpDelimiter}'\n${wallpaper}\n${wpDelimiter}\n)\n`;

    // Run built-in template processor only if there are templates configured
    if (content) {
      const delimiter = "THEME_CONFIG_EOF_" + Math.random().toString(36).substr(2, 9);
      script += `cat > '${pathEsc}' << '${delimiter}'\n${content}\n${delimiter}\n`;

      // Use the nosd-theme template processor binary
      // Don't pass --mode so templates get both dark and light colors (e.g., zed.json needs both)
      // Pass --default-mode so "default" in templates resolves to the current theme mode
      const schemeType = getSchemeType();
      script += `${TemplateRegistry.themeProcessorCmd()} "$NOSD_WP_PATH" --scheme-type ${schemeType} --config '${pathEsc}' --default-mode ${mode}${accentOverrideArg()}\n`;
    }

    script += buildUserTemplateCommand("$NOSD_WP_PATH", mode);

    return script + "\n";
  }

  // ================================================================================
  // USER TEMPLATES, advanced usage
  // ================================================================================
  function buildUserTemplateCommand(input, mode) {
    if (!Settings.data.templates.enableUserTheming)
      return "";

    const userConfigPath = getUserConfigPath();
    let script = "\n# Execute user config if it exists\n";
    script += `if [ -f '${userConfigPath}' ]; then\n`;
    // If input is a shell variable (starts with $), use double quotes to allow expansion
    // Otherwise, use single quotes for safety with file paths
    const inputQuoted = input.startsWith("$") ? `"${input}"` : `'${input.replace(/'/g, "'\\''")}'`;

    const schemeType = getSchemeType();
    // Don't pass --mode so user templates get both dark and light colors
    // Pass --default-mode so "default" in templates resolves to the current theme mode
    script += `  ${TemplateRegistry.themeProcessorCmd()} ${inputQuoted} --scheme-type ${schemeType} --config '${userConfigPath}' --default-mode ${mode}${accentOverrideArg()}\n`;
    script += "fi";

    return script;
  }

  function buildUserTemplateCommandForPredefined(schemeData, mode, wallpaperPath) {
    if (!Settings.data.templates.enableUserTheming)
      return "";

    const userConfigPath = getUserConfigPath();

    // Reuse the scheme JSON already written by processPredefinedScheme()
    const schemeJsonPathEsc = schemeJsonPath.replace(/'/g, "'\\''");
    const wpArg = wallpaperPath ? `'${wallpaperPath.replace(/'/g, "'\\''")}'` : "";

    let script = "\n# Execute user templates with predefined scheme colors\n";
    script += `if [ -f '${userConfigPath}' ]; then\n`;
    // Use --scheme flag with the already-written scheme JSON
    // Don't pass --mode so user templates get both dark and light colors
    // Pass --default-mode so "default" in templates resolves to the current theme mode
    // Pass wallpaper as positional arg so image_path is available in templates
    script += `  ${TemplateRegistry.themeProcessorCmd()} ${wpArg} --scheme '${schemeJsonPathEsc}' --config '${userConfigPath}' --default-mode ${mode}${accentOverrideArg()}\n`;
    script += "fi";

    return script;
  }

  function getUserConfigPath() {
    return (Settings.configDir + "user-templates.toml").replace(/'/g, "'\\''");
  }

  // ================================================================================
  // DEBOUNCE TIMER
  // ================================================================================
  function executePendingRequest() {
    Logger.d("TemplateProcessor", `executePendingRequest: hasWallpaper=${!!pendingWallpaperRequest}, hasPredefined=${!!pendingPredefinedRequest}`);
    if (pendingWallpaperRequest) {
      const req = pendingWallpaperRequest;
      pendingWallpaperRequest = null;
      executeWallpaperColors(req.wallpaperPath, req.mode);
    } else if (pendingPredefinedRequest) {
      const req = pendingPredefinedRequest;
      pendingPredefinedRequest = null;
      executePredefinedScheme(req.schemeData, req.mode, req.wallpaperPath);
    } else {
      Logger.d("TemplateProcessor", "executePendingRequest: no pending request");
    }
  }

  Timer {
    id: debounceTimer
    interval: 150
    repeat: false
    onTriggered: {
      Logger.d("TemplateProcessor", `debounceTimer fired: processRunning=${generateProcess.running}`);
      // Kill any running process before starting new one
      if (generateProcess.running) {
        Logger.d("TemplateProcessor", "debounceTimer: stopping running process");
        generateProcess.running = false;
        // executePendingRequest will be called from onExited
      } else {
        executePendingRequest();
      }
    }
  }

  // ================================================================================
  // PROCESSES
  // ================================================================================
  Process {
    id: generateProcess
    workingDirectory: Quickshell.shellDir
    running: false

    onExited: function (exitCode, exitStatus) {
      // Execute any pending request (handles both kill case and debounce timer interval case)
      if (pendingWallpaperRequest || pendingPredefinedRequest) {
        Logger.d("TemplateProcessor", "generateProcess onExited: has pending request, executing");
        executePendingRequest();
      } else if (exitCode === 0) {
        // No pending request and successful completion - emit signal
        root.runUndoHooks();
        root.colorsGenerated();
      }
    }

    stderr: StdioCollector {
      onStreamFinished: {
        const text = this.text.trim();
        if (text && text.includes("Template error:")) {
          const errorLines = text.split("\n").filter(l => l.includes("Template error:"));
          const errors = errorLines.slice(0, 3).join("\n") + (errorLines.length > 3 ? `\n... (+${errorLines.length - 3} more)` : "");
          Logger.w("TemplateProcessor", errors);
          ToastService.showWarning(I18n.tr("toast.theming-processor-failed.title"), errors);
        }
      }
    }
  }
}
