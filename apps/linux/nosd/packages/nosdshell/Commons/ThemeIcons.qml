pragma Singleton

import QtQuick
import Quickshell
import qs.Commons

Singleton {
  id: root

  property real scoreThreshold: 0.2

  // Manual overrides for tricky apps
  property var substitutions: ({
                                 "code-url-handler": "visual-studio-code",
                                 "Code": "visual-studio-code",
                                 "gnome-tweaks": "org.gnome.tweaks",
                                 "pavucontrol-qt": "pavucontrol",
                                 "wps": "wps-office2019-kprometheus",
                                 "wpsoffice": "wps-office2019-kprometheus",
                                 "footclient": "foot"
                               })

  // Dynamic fixups
  property var regexSubstitutions: [
    {
      "regex": /^steam_app_(\d+)$/,
      "replace": "steam_icon_$1"
    },
    {
      "regex": /Minecraft.*/,
      "replace": "minecraft-launcher"
    },
    {
      "regex": /.*polkit.*/,
      "replace": "system-lock-screen"
    },
    {
      "regex": /gcr.prompter/,
      "replace": "system-lock-screen"
    }
  ]

  property list<DesktopEntry> entryList: []
  property var preppedNames: []
  property var preppedIcons: []
  property var preppedIds: []
  // appId -> resolved icon name. This sits on delegate bindings that
  // re-evaluate on every window-list change, while the resolution fallback
  // chain (fuzzy sorts over all entries + a clean match scan) is expensive,
  // so resolve each appId once. Invalidated in refreshEntries().
  property var _iconNameCache: (new Map())

  Component.onCompleted: refreshEntries()

  Connections {
    target: DesktopEntries.applications
    function onValuesChanged() {
      refreshEntries();
    }
  }

  function refreshEntries() {
    if (typeof DesktopEntries === 'undefined')
      return;

    const values = Array.from(DesktopEntries.applications.values);
    if (values) {
      entryList = values.sort((a, b) => a.name.localeCompare(b.name));
      // The entry set changed: cached icon-name resolutions may be stale.
      _iconNameCache = new Map();
      updatePreppedData();
    }
  }

  function updatePreppedData() {
    const list = Array.from(entryList);
    preppedNames = list.map(a => ({
                                    name: `${a.name} `.toLowerCase(),
                                    entry: a
                                  }));
    preppedIcons = list.map(a => ({
                                    name: `${a.icon} `.toLowerCase(),
                                    entry: a
                                  }));
    preppedIds = list.map(a => ({
                                  name: `${a.id} `.toLowerCase(),
                                  entry: a
                                }));
  }

  function iconForAppId(appId, fallbackName) {
    const fallback = fallbackName || "application-x-executable";
    if (!appId)
      return iconFromName(fallback, fallback);

    let iconName = _iconNameCache.get(appId);
    if (iconName === undefined) {
      iconName = resolveIconName(appId);
      _iconNameCache.set(appId, iconName);
    }
    return iconFromName(iconName, fallback);
  }

  // Only the name resolution is cached; the iconPath lookup stays live so a
  // runtime icon theme change is still picked up.
  function resolveIconName(appId) {
    const entry = findAppEntry(appId);
    if (entry) {
      return entry.icon;
    }

    // Reverse-domain app ids (org.gnome.Calculator) are reported in varying
    // case by compositors; themes like papirus store the capitalised leaf.
    if (!iconExists(appId) && iconExists(lastSegmentTitleCase(appId)))
      return lastSegmentTitleCase(appId);
    return appId;
  }

  function lastSegmentTitleCase(name) {
    const dot = name.lastIndexOf(".");
    if (dot < 0 || dot === name.length - 1)
      return name;
    const seg = name.substring(dot + 1);
    return name.substring(0, dot + 1) + seg.charAt(0).toUpperCase() + seg.slice(1);
  }

  // Robust lookup strategy
  function findAppEntry(str) {
    if (!str || str.length === 0)
      return null;

    let result = null;

    if (result = checkHeuristic(str))
      return result;
    if (result = checkSubstitutions(str))
      return result;
    if (result = checkRegex(str))
      return result;
    if (result = checkSimpleTransforms(str))
      return result;
    if (result = checkFuzzySearch(str))
      return result;
    if (result = checkCleanMatch(str))
      return result;

    return null;
  }

  function iconFromName(iconName, fallbackName) {
    const fallback = fallbackName || "application-x-executable";
    try {
      if (iconName && typeof Quickshell !== 'undefined' && Quickshell.iconPath) {
        const p = Quickshell.iconPath(iconName, fallback);
        if (p && p !== "")
          return p;
      }
    } catch (e) {}

    try {
      return Quickshell.iconPath ? (Quickshell.iconPath(fallback, true) || "") : "";
    } catch (e2) {
      return "";
    }
  }

  // Freedesktop symbolic convention: assets named *-symbolic (or stored under
  // a symbolic/ directory, e.g. Papirus) are monochrome glyphs meant to be
  // tinted to the surface ink instead of drawn as-is.
  function isSymbolicPath(path) {
    return /(-symbolic|\/symbolic\/)/i.test(String(path ?? ""));
  }

  function distroLogoPath() {
    try {
      return (typeof OSInfo !== 'undefined' && OSInfo.distroIconPath) ? OSInfo.distroIconPath : "";
    } catch (e) {
      return "";
    }
  }

  // The single source of the launcher icon (DESIGN §1.9): themed
  // `deepin-launcher`, then `start-here`, then the bundled DDE artwork. The
  // fashion dock tile, the efficient taskbar launcher plugin and the
  // status-bar launcher widget all call this, so the three surfaces cannot
  // drift apart — previously the dock resolved the chain inline while the bar
  // widget fell back to the Tabler "rocket" glyph. A user-chosen custom icon
  // still wins at the call sites (DESIGN §1.9).
  function launcherIconPath() {
    const themed = fashionForAny(["deepin-launcher", "start-here"]);
    if (themed !== "")
      return themed;
    // A URL, not a bare path: Quickshell's IconImage resolves a bare path
    // against its own qrc: location and fails to open it.
    return "file://" + Quickshell.shellDir + "/Assets/DDE/deepin-icon-theme/deepin/places/96/deepin-launcher.svg";
  }

  // --- Lookup Helpers ---

  function checkHeuristic(str) {
    if (typeof DesktopEntries !== 'undefined' && DesktopEntries.heuristicLookup) {
      const entry = DesktopEntries.heuristicLookup(str);
      if (entry)
        return entry;
    }
    return null;
  }

  function checkSubstitutions(str) {
    let effectiveStr = substitutions[str];
    if (!effectiveStr)
      effectiveStr = substitutions[str.toLowerCase()];

    if (effectiveStr && effectiveStr !== str) {
      return findAppEntry(effectiveStr);
    }
    return null;
  }

  function checkRegex(str) {
    for (let i = 0; i < regexSubstitutions.length; i++) {
      const sub = regexSubstitutions[i];
      const replaced = str.replace(sub.regex, sub.replace);
      if (replaced !== str) {
        return findAppEntry(replaced);
      }
    }
    return null;
  }

  function checkSimpleTransforms(str) {
    if (typeof DesktopEntries === 'undefined' || !DesktopEntries.byId)
      return null;

    const lower = str.toLowerCase();

    const variants = [str, lower, getFromReverseDomain(str), getFromReverseDomain(str)?.toLowerCase(), normalizeWithHyphens(str), str.replace(/_/g, '-').toLowerCase(), str.replace(/-/g, '_').toLowerCase()];

    for (let i = 0; i < variants.length; i++) {
      const variant = variants[i];
      if (variant) {
        const entry = DesktopEntries.byId(variant);
        if (entry)
          return entry;
      }
    }
    return null;
  }

  function checkFuzzySearch(str) {

    // Check filenames (IDs) first
    if (preppedIds.length > 0) {
      let results = fuzzyQuery(str, preppedIds);
      if (results.length === 0) {
        const underscored = str.replace(/-/g, '_').toLowerCase();
        if (underscored !== str)
          results = fuzzyQuery(underscored, preppedIds);
      }
      if (results.length > 0)
        return results[0];
    }

    // Then icons
    if (preppedIcons.length > 0) {
      const results = fuzzyQuery(str, preppedIcons);
      if (results.length > 0)
        return results[0];
    }

    // Then names
    if (preppedNames.length > 0) {
      const results = fuzzyQuery(str, preppedNames);
      if (results.length > 0)
        return results[0];
    }

    return null;
  }

  function checkCleanMatch(str) {
    if (!str || str.length <= 3)
      return null;
    if (typeof DesktopEntries === 'undefined' || !DesktopEntries.byId)
      return null;

    // Aggressive fallback: strip all separators
    const cleanStr = str.toLowerCase().replace(/[\.\-_]/g, '');
    const list = Array.from(entryList);

    for (let i = 0; i < list.length; i++) {
      const entry = list[i];
      const cleanId = (entry.id || "").toLowerCase().replace(/[\.\-_]/g, '');
      if (cleanId.includes(cleanStr) || cleanStr.includes(cleanId)) {
        return entry;
      }
    }
    return null;
  }

  function fuzzyQuery(search, preppedData) {
    if (!search || !preppedData || preppedData.length === 0)
      return [];
    const needle = String(search).toLowerCase();
    let best = null;
    let bestScore = -1;
    for (let i = 0; i < preppedData.length; i++) {
      const item = preppedData[i];
      const name = item.name || "";
      let score = -1;
      if (name === needle) {
        score = 1000;
      } else if (name.startsWith(needle)) {
        score = 800 - name.length;
      } else {
        const idx = name.indexOf(needle);
        if (idx >= 0) {
          score = 500 - Math.min(idx, 100) - (name.length - idx) * 0.1;
        } else {
          let pos = 0;
          let gaps = 0;
          let matched = true;
          for (let k = 0; k < needle.length; k++) {
            const found = name.indexOf(needle[k], pos);
            if (found < 0) {
              matched = false;
              break;
            }
            gaps += found - pos;
            pos = found + 1;
          }
          if (matched)
            score = 100 - gaps;
        }
      }
      if (score > bestScore) {
        bestScore = score;
        best = item.entry;
      }
    }
    return best ? [best] : [];
  }

  // Resolve a themed status icon for the efficient taskbar: try the
  // "<base>-symbolic" variant first, then the plain name.
  // Returns "" when the theme has neither (caller falls back to a glyph).
  function symbolicFor(baseName) {
    if (!baseName || baseName.length === 0)
      return "";
    const sym = baseName + "-symbolic";
    if (iconExists(sym))
      return iconFromName(sym, "");
    if (iconExists(baseName))
      return iconFromName(baseName, "");
    return "";
  }

  // First resolvable candidate from an ordered list
  function symbolicForAny(names) {
    if (!names)
      return "";
    for (var i = 0; i < names.length; i++) {
      var path = symbolicFor(names[i]);
      if (path !== "")
        return path;
    }
    return "";
  }

  // Strict variant for the efficient taskbar: only the *-symbolic icon is
  // acceptable. Status icons are flattened by alpha when recolored, so a
  // full-color fallback (e.g. a filled panel icon) would paint a solid blob.
  // "" falls back to the caller's glyph, keeping every plugin icon at the
  // same thin stroke weight.
  function symbolicOnly(baseName) {
    if (!baseName || baseName.length === 0)
      return "";
    const sym = baseName + "-symbolic";
    return iconExists(sym) ? iconFromName(sym, "") : "";
  }

  function symbolicOnlyAny(names) {
    if (!names)
      return "";
    for (var i = 0; i < names.length; i++) {
      var path = symbolicOnly(names[i]);
      if (path !== "")
        return path;
    }
    return "";
  }

  // Resolve a themed status icon for the fashion dock: prefer the plain
  // (full-color) name, fall back to the "*-symbolic" variant.
  // Returns "" when the theme has neither (caller falls back to a glyph).
  // Callers should tint the result only when it contains "-symbolic".
  function fashionFor(baseName) {
    if (!baseName || baseName.length === 0)
      return "";
    if (iconExists(baseName))
      return iconFromName(baseName, "");
    const sym = baseName + "-symbolic";
    if (iconExists(sym))
      return iconFromName(sym, "");
    return "";
  }

  function fashionForAny(names) {
    if (!names)
      return "";
    for (var i = 0; i < names.length; i++) {
      var path = fashionFor(names[i]);
      if (path !== "")
        return path;
    }
    return "";
  }

  function iconExists(iconName) {
    if (!iconName || iconName.length === 0)
      return false;
    if (iconName.startsWith("/"))
      return true;

    const path = Quickshell.iconPath(iconName, true);
    return path && path.length > 0 && !path.includes("image-missing");
  }

  function getFromReverseDomain(str) {
    if (!str)
      return "";
    return str.split('.').slice(-1)[0];
  }

  function normalizeWithHyphens(str) {
    if (!str)
      return "";
    return str.toLowerCase().replace(/\s+/g, "-");
  }
}
