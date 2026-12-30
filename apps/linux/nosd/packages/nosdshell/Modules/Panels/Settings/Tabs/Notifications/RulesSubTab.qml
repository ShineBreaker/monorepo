import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.Commons
import qs.Services.System
import qs.Services.UI
import qs.Widgets

ColumnLayout {
  id: root
  spacing: 0
  Layout.fillWidth: true
  visible: Settings.data.notifications.enabled

  property var rules: []

  ListModel {
    id: rulesModel
  }

  NosdSubscription {
    topics: ["notifications.state"]
    active: root.visible
  }

  function _syncRulesModel(next) {
    const rows = next || [];
    for (let i = rulesModel.count - 1; i >= rows.length; --i)
      rulesModel.remove(i);
    for (let i = 0; i < rows.length; ++i) {
      const rule = rows[i] || {};
      const pattern = String(rule.pattern || "");
      const action = String(rule.action || "block");
      if (i < rulesModel.count) {
        const cur = rulesModel.get(i);
        if (cur.pattern !== pattern)
          rulesModel.setProperty(i, "pattern", pattern);
        if (cur.action !== action)
          rulesModel.setProperty(i, "action", action);
      } else {
        rulesModel.append({
                            "pattern": pattern,
                            "action": action
                          });
      }
    }
  }

  function _setRules(next) {
    root.rules = next;
    root._syncRulesModel(next);
  }

  function _syncRules() {
    const raw = NosdCore.topic("notifications.state").data.rules;
    const next = [];
    if (raw) {
      for (let i = 0; i < raw.length; i++)
        next.push(raw[i]);
    }
    root._setRules(next);
  }

  Component.onCompleted: Qt.callLater(() => root._syncRules())

  Connections {
    target: NosdCore.topic("notifications.state")
    function onRevChanged() {
      Qt.callLater(() => root._syncRules());
    }
    function onReadyChanged() {
      Qt.callLater(() => root._syncRules());
    }
  }

  function _saveToService() {
    root._setRules((root.rules || []).filter(r => ((r.pattern || "").trim() !== "")));
    NosdCore.call("notifications.set_rules", {
                    "rules": root.rules
                  });
  }

  function _removeRule(index) {
    var arr = (root.rules || []).slice();
    arr.splice(index, 1);
    root._setRules(arr);
    _saveToService();
  }

  // SettingsGroup 1: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true
    NotificationRuleEditPopup {
      id: editPopup
      parent: Overlay.overlay
    }

    function openEdit(index, patternVal, actionVal) {
      editPopup.editIndex = index;
      editPopup.patternValue = patternVal || "";
      editPopup.actionValue = actionVal || "block";

      try {
        editPopup.saved.disconnect(editPopup._savedSlot);
      } catch (e) {}

      editPopup._savedSlot = function (pattern, action) {
        const trimmed = (pattern || "").trim();
        if (trimmed === "")
          return;
        var arr = (root.rules || []).slice();
        var rule = {
          "pattern": trimmed,
          "action": action
        };
        if (index >= 0 && index < arr.length) {
          arr[index] = rule;
        } else {
          arr.push(rule);
        }
        root._setRules(arr);
        _saveToService();
      };

      editPopup.saved.connect(editPopup._savedSlot);
      PanelService.hostSettingsPopup(editPopup, null);
      editPopup.open();
    }
  }

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
  }
  // SettingsGroup 2: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true
    ListView {
      id: rulesList
      Layout.fillWidth: true
      Layout.preferredHeight: contentHeight
      clip: true
      interactive: false
      boundsBehavior: Flickable.StopAtBounds
      spacing: Style.settingsGroupGap
      model: rulesModel

      delegate: NDccRow {
        id: entryDelegate
        required property int index
        required property string pattern
        required property string action

        readonly property bool isRegex: pattern.length >= 3 && pattern.startsWith("/") && pattern.endsWith("/")

        width: rulesList.width
        height: implicitHeight
        clickable: true
        onClicked: root.openEdit(entryDelegate.index, entryDelegate.pattern, entryDelegate.action)

        NLabel {
          Layout.fillWidth: true
          label: (entryDelegate.isRegex ? "regex: " : "") + entryDelegate.pattern
          description: entryDelegate.action === "block" ? I18n.tr("panels.notifications.rules-action-block") : (entryDelegate.action === "mute" ? I18n.tr("panels.notifications.rules-action-mute") : I18n.tr("panels.notifications.rules-action-hide"))
          labelColor: entryDelegate.pattern ? Colors.accent : Colors.onShell
          labelWeight: Style.fontWeightRegular
        }

        NIconButton {
          icon: "settings"
          tooltipText: I18n.tr("common.edit")
          onClicked: root.openEdit(entryDelegate.index, entryDelegate.pattern, entryDelegate.action)
        }

        NIconButton {
          icon: "trash"
          tooltipText: I18n.tr("panels.notifications.rules-delete")
          onClicked: root._removeRule(entryDelegate.index)
        }
      }

      footer: NDccRow {
        width: rulesList.width
        clickable: true
        onClicked: root.openEdit(-1, "", "block")
        NIcon {
          icon: "add"
          color: Colors.onShell
        }
        NText {
          text: I18n.tr("panels.notifications.rules-add")
          Layout.fillWidth: true
        }
      }
    }
  }
}
