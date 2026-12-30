import QtQuick
import QtQuick.Effects
import Quickshell
import Quickshell.Widgets
import qs.Commons

Item {
  id: root

  property real radius: 0
  property string imagePath: ""
  property string fallbackImagePath: ""
  property string fallbackIcon: ""
  property real fallbackIconSize: Style.fontSizeXXL
  property real borderWidth: 0
  property color borderColor: "transparent"
  property int imageFillMode: Image.PreserveAspectCrop
  // 按目标显示尺寸解码；默认 (0, 0) 保持原图尺寸。
  property size sourceSize: Qt.size(0, 0)
  // Ink for monochrome *-symbolic sources (freedesktop: symbolic assets are
  // meant to be tinted to the surface foreground — ThemeIcons.isSymbolicPath).
  // "transparent" disables, keeping colored artwork and photos untouched.
  property color symbolicColor: "transparent"

  // A source that reported Image.Error stays out of the fallback chain for the
  // rest of this item's life, so a live item never re-requests a URL it already
  // failed to open (a cached notification PNG that was evicted still addressed
  // by a row, a deleted custom avatar). Without this the loader keeps the dead
  // URL and its Image re-errors on every binding refresh instead of falling
  // through to fallbackImagePath, then to the glyph.
  property bool _imageFailed: false
  property bool _fallbackFailed: false
  onImagePathChanged: {
    _imageFailed = false;
    _fallbackFailed = false;
  }
  onFallbackImagePathChanged: _fallbackFailed = false

  // Fallback chain: the requested image, then fallbackImagePath when one is
  // configured, then nothing (nothing = the glyph below).
  readonly property string _effectiveSource: {
    if (imagePath !== "" && !_imageFailed) {
      return imagePath;
    }
    if (fallbackImagePath !== "" && !_fallbackFailed) {
      return fallbackImagePath;
    }
    return "";
  }
  readonly property bool _isAnimated: _effectiveSource.toLowerCase().endsWith(".gif")
  readonly property Item imageSource: imageSourceLoader.item
  // The glyph is the last resort: no image left to render at all
  readonly property bool showFallback: fallbackIcon !== "" && _effectiveSource === ""
  readonly property int status: imageSource ? imageSource.status : Image.Null
  readonly property bool _isSymbolicSource: symbolicColor.a > 0 && ThemeIcons.isSymbolicPath(_effectiveSource)

  // The Loader only tracks component load, so the image status has to report back here
  function noteImageStatus(imageStatus) {
    if (imageStatus !== Image.Error) {
      return;
    }
    const failed = root._effectiveSource;
    if (failed === "") {
      return;
    }
    // Deferred: this runs inside the Image's statusChanged handler, and latching
    // the failure re-evaluates the Loader that owns the emitting item. Both
    // latches are set here (one path may be both) so a pair of equal dead
    // sources cannot bounce the loader between them.
    Qt.callLater(function () {
      if (!root || root._effectiveSource !== failed) {
        return;
      }
      if (failed === root.imagePath) {
        root._imageFailed = true;
      }
      if (failed === root.fallbackImagePath) {
        root._fallbackFailed = true;
      }
    });
  }

  Rectangle {
    anchors.fill: parent
    radius: root.radius
    color: "transparent"
    border.width: root.borderWidth
    border.color: root.borderColor

    Loader {
      id: imageSourceLoader
      anchors.fill: parent
      anchors.margins: root.borderWidth
      active: root._effectiveSource !== ""
      sourceComponent: root._isAnimated ? animatedComponent : staticComponent
    }

    Component {
      id: staticComponent
      Image {
        visible: false
        source: root._effectiveSource
        mipmap: true
        smooth: true
        asynchronous: true
        antialiasing: true
        fillMode: root.imageFillMode
        sourceSize: root.sourceSize
        onStatusChanged: root.noteImageStatus(status)
      }
    }

    Component {
      id: animatedComponent
      AnimatedImage {
        visible: false
        source: root._effectiveSource
        mipmap: true
        smooth: true
        asynchronous: true
        antialiasing: true
        fillMode: root.imageFillMode
        sourceSize: root.sourceSize
        playing: true
        onStatusChanged: root.noteImageStatus(status)
      }
    }

    // Fallback texture provider to avoid null source warnings
    ShaderEffectSource {
      id: _safeFallback
      sourceItem: Rectangle {
        width: 1
        height: 1
        color: "transparent"
      }
      visible: false
      live: false
    }

    ShaderEffect {
      anchors.fill: parent
      anchors.margins: root.borderWidth
      visible: !root.showFallback && !root._isSymbolicSource && root.imageSource !== null && root.status === Image.Ready
      property var source: root.imageSource ?? _safeFallback
      property real itemWidth: width
      property real itemHeight: height
      property real sourceWidth: root.imageSource?.sourceSize.width ?? 0
      property real sourceHeight: root.imageSource?.sourceSize.height ?? 0
      property real cornerRadius: Math.max(0, root.radius - root.borderWidth)
      property real imageOpacity: 1.0
      property int fillMode: root.imageFillMode

      fragmentShader: Qt.resolvedUrl(Quickshell.shellDir + "/Shaders/qsb/rounded_image.frag.qsb")
      supportsAtlasTextures: false
      blending: true
    }

    // Symbolic source: the glyph's own alpha is the mask, so the flat ink
    // silhouette needs no radius clip. PreserveAspectFit keeps it uncropped.
    NSymbolicImage {
      anchors.fill: parent
      anchors.margins: root.borderWidth
      visible: root._isSymbolicSource && root.status === Image.Ready
      source: root._isSymbolicSource ? root._effectiveSource : ""
      color: root.symbolicColor
      fillMode: Image.PreserveAspectFit
      smooth: true
      asynchronous: true
    }

    NIcon {
      anchors.fill: parent
      anchors.margins: root.borderWidth
      visible: root.showFallback
      icon: root.fallbackIcon
      pointSize: root.fallbackIconSize
    }
  }
}
