#!/usr/bin/env bash
# 自动化验收：APK 结构 + 目录分流单测。
# README 第 6 节的跨 profile 真机用例需实体设备与 Island，不在本脚本范围。
set -uo pipefail

cd "$(dirname "$0")/.." || exit 1

AAPT2="${ANDROID_HOME:-$HOME/Programs/Android/SDK}/build-tools/36.0.0/aapt2"
APK="app/build/outputs/apk/debug/app-debug.apk"
fail=0

check() {
    if [ "$2" = "$3" ]; then
        echo "  ok   $1"
    else
        echo "  FAIL $1: 期望 [$3] 实得 [$2]"
        fail=1
    fi
}

echo "== 构建 =="
JAVA_HOME="${JAVA_HOME:-/gnu/store/bd3pbq13ai8rhy67n7156q8c98nf4awr-openjdk-17.0.10-jdk}" \
ANDROID_HOME="${ANDROID_HOME:-$HOME/Programs/Android/SDK}" \
GRADLE_USER_HOME="$PWD/gradle-home" \
gradle --no-daemon assembleDebug testDebugUnitTest -q 2>&1 | grep -E "FAIL|error:" && fail=1
[ -f "$APK" ] || { echo "  FAIL APK 未生成: $APK"; exit 1; }
echo "  ok   APK 已生成 ($(stat -c%s "$APK") 字节)"

echo "== APK 结构 =="
badging="$("$AAPT2" dump badging "$APK")"
check "包名" "$(grep -o "name='[^']*'" <<<"$badging" | head -1 | cut -d"'" -f2)" \
      "com.brokenshine.crossinbox"
check "minSdk=29" "$(grep -c "minSdkVersion:'29'" <<<"$badging")" "1"
check "targetSdk=36" "$(grep -c "targetSdkVersion:'36'" <<<"$badging")" "1"

# 零权限是拍板决策之一：manifest 里出现任何 uses-permission 都算失败
perm_count="$("$AAPT2" dump xmltree "$APK" --file AndroidManifest.xml | grep -c 'uses-permission')"
check "零权限声明" "$perm_count" "0"

manifest="$("$AAPT2" dump xmltree "$APK" --file AndroidManifest.xml)"
check "注册 SEND" \
      "$(grep -c 'android.intent.action.SEND"' <<<"$manifest")" "1"
check "注册 SEND_MULTIPLE" \
      "$(grep -c 'android.intent.action.SEND_MULTIPLE"' <<<"$manifest")" "1"
check "mimeType 通配 */*" \
      "$(grep -c 'mimeType.*"\*/\*"' <<<"$manifest")" "2"

echo "== 单测 =="
result="app/build/test-results/testDebugUnitTest/TEST-com.brokenshine.crossinbox.SavePlanTest.xml"
[ -f "$result" ] || { echo "  FAIL 单测结果缺失"; fail=1; }
if [ -f "$result" ]; then
    check "无失败" "$(grep -o 'failures="[0-9]*"' "$result" | cut -d'"' -f2)" "0"
    check "无错误" "$(grep -o 'errors="[0-9]*"' "$result" | cut -d'"' -f2)" "0"
    check "用例数" "$(grep -o 'tests="[0-9]*"' "$result" | cut -d'"' -f2)" "7"
fi

echo
if [ "$fail" = 0 ]; then
    echo "自动化验收全部通过。"
else
    echo "有验收项未通过。"
fi
echo "注意：跨 profile 双向搬运（README 第 6 节用例 1、2）仍需实体设备 + Island 真机验证。"
exit "$fail"
