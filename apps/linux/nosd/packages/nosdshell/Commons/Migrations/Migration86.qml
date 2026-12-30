import QtQuick

QtObject {
  function migrate(adapter, logger, rawJson) {
    logger.i("Settings", "Migrating settings to v86 (native clipboard removed watch command keys)");

    // 剪贴板历史改由 nosd-daemon 原生 Wayland data-control 监听，不再有用户
    // 配置的外部 watcher 命令。旧用户配置里残留的两个键直接删掉。
    if (rawJson?.appLauncher) {
      delete rawJson.appLauncher.clipboardWatchTextCommand;
      delete rawJson.appLauncher.clipboardWatchImageCommand;
    }

    return true;
  }
}
