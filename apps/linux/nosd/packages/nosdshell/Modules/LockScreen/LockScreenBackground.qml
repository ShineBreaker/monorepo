import Nosd.Core 1.0
import QtQuick
import QtQuick.Effects
import Quickshell
import qs.Commons
import qs.Services.Compositor
import qs.Services.Power
import qs.Services.UI

Item {
  id: root
  anchors.fill: parent

  // Cached wallpaper path - exposed for parent components
  property string resolvedWallpaperPath: ""
  // Pre-blurred variant produced by the daemon pre-blur cache (empty until ready/unavailable)
  property string resolvedBlurredPath: ""
  readonly property bool usePreBlurred: resolvedBlurredPath !== "" && Settings.data.general.lockScreenBlur > 0 && !PerformanceModeState.performanceMode
  property color tintColor: Colors.veilWallpaper

  required property var screen

  // Request preprocessed wallpaper when lock screen becomes active or dimensions change
  Component.onCompleted: {
    if (screen) {
      Qt.callLater(requestCachedWallpaper);
    }
  }

  onWidthChanged: {
    if (screen && width > 0 && height > 0) {
      Qt.callLater(requestCachedWallpaper);
    }
  }

  onHeightChanged: {
    if (screen && width > 0 && height > 0) {
      Qt.callLater(requestCachedWallpaper);
    }
  }

  // Listen for wallpaper changes
  Connections {
    target: WallpaperUi
    function onWallpaperChanged(screenName, path) {
      if (screen && screenName === screen.name) {
        Qt.callLater(requestCachedWallpaper);
      }
    }
  }

  // Listen for display scale changes
  property var compositorDisplayScales: NosdCore.topic("compositor.state").data.displayScales
  onCompositorDisplayScalesChanged: {
    if (screen && width > 0 && height > 0) {
      Qt.callLater(requestCachedWallpaper);
    }
  }

  function requestCachedWallpaper() {
    if (!screen || width <= 0 || height <= 0) {
      return;
    }

    // Check for solid color mode first
    if (Settings.data.wallpaper.useSolidColor) {
      resolvedWallpaperPath = "";
      return;
    }

    const originalPath = WallpaperUi.getWallpaper(screen.name) || "";
    if (originalPath === "") {
      resolvedWallpaperPath = "";
      return;
    }

    // Handle solid color paths
    if (WallpaperUi.isSolidColorPath(originalPath)) {
      resolvedWallpaperPath = "";
      return;
    }

    if (!ImagingUi || !ImagingUi.initialized) {
      // Fallback to original if services not ready
      resolvedWallpaperPath = originalPath;
      return;
    }

    const compositorScale = CompositorUi.getDisplayScale(screen.name);
    const targetWidth = Math.round(width * compositorScale);
    const targetHeight = Math.round(height * compositorScale);
    if (targetWidth <= 0 || targetHeight <= 0) {
      return;
    }

    // Don't set resolvedWallpaperPath until cache is ready
    // This prevents loading the original huge image
    // Async callbacks may outlive this component (the lock screen Loader unloads us
    // on unlock). Capture root: after destruction the reference reads null, so stale
    // callbacks bail out instead of writing to the read-only global object.
    const self = root;
    ImagingUi.getLarge(originalPath, targetWidth, targetHeight, function (cachedPath, success) {
      if (!self) {
        return;
      }
      if (success) {
        self.resolvedWallpaperPath = cachedPath;
      } else {
        // Only fall back to original if caching failed
        self.resolvedWallpaperPath = originalPath;
      }
    });

    // Pre-blurred variant replaces the live MultiEffect blur when available
    if (ImagingUi.blurToolAvailable && Settings.data.general.lockScreenBlur > 0 && !PerformanceModeState.performanceMode) {
      ImagingUi.getBlurred(originalPath, targetWidth, targetHeight, function (cachedPath, success) {
        if (!self || !success) {
          return;
        }
        Logger.d("LockScreen", "Using pre-blurred wallpaper:", cachedPath);
        self.resolvedBlurredPath = cachedPath;
      });
    } else {
      resolvedBlurredPath = "";
    }
  }

  // Background - solid color or black fallback
  Rectangle {
    anchors.fill: parent
    color: Settings.data.wallpaper.useSolidColor ? Settings.data.wallpaper.solidColor : Colors.veilWallpaper
  }

  Image {
    id: lockBgImage
    visible: source !== "" && Settings.data.wallpaper.enabled && !Settings.data.wallpaper.useSolidColor && (!PerformanceModeState.performanceMode || !Settings.data.performance.disableWallpaper) && !root.usePreBlurred
    anchors.fill: parent
    fillMode: Image.PreserveAspectCrop
    source: resolvedWallpaperPath
    sourceSize: screen ? ImagingUi.wallpaperDecodeSize(screen.name, width, height) : Qt.size(0, 0)
    cache: false
    smooth: true
    mipmap: false
    antialiasing: true

    layer.enabled: visible && Settings.data.general.lockScreenBlur > 0 && !PerformanceModeState.performanceMode
    layer.smooth: false
    layer.effect: MultiEffect {
      blurEnabled: true
      blur: Settings.data.general.lockScreenBlur
      blurMax: 48
    }

    // Tint overlay
    Rectangle {
      anchors.fill: parent
      color: root.tintColor
      opacity: Settings.data.general.lockScreenTint
    }
  }

  // Pre-blurred wallpaper (daemon pre-blur output, exact screen size) - no live blur needed
  Image {
    id: blurredBgImage
    visible: root.usePreBlurred && status === Image.Ready && Settings.data.wallpaper.enabled && !Settings.data.wallpaper.useSolidColor
    anchors.fill: parent
    fillMode: Image.PreserveAspectCrop
    source: root.resolvedBlurredPath
    sourceSize: screen ? ImagingUi.wallpaperDecodeSize(screen.name, width, height) : Qt.size(0, 0)
    cache: false
    asynchronous: true
    smooth: true
    mipmap: false
    antialiasing: true

    // Tint overlay
    Rectangle {
      anchors.fill: parent
      color: root.tintColor
      opacity: Settings.data.general.lockScreenTint
    }
  }

  Rectangle {
    visible: !Settings.data.wallpaper.useSolidColor
    anchors.fill: parent
    gradient: Gradient {
      GradientStop {
        position: 0.0
        color: Qt.alpha(Colors.veilWallpaper, 0.4)
      }
      GradientStop {
        position: 0.3
        color: Qt.alpha(Colors.veilWallpaper, 0.2)
      }
      GradientStop {
        position: 0.7
        color: Qt.alpha(Colors.veilWallpaper, 0.25)
      }
      GradientStop {
        position: 1.0
        color: Qt.alpha(Colors.veilWallpaper, 0.5)
      }
    }
  }

  // Screen corners for lock screen
  Item {
    anchors.fill: parent
    visible: Settings.data.general.showScreenCorners

    property color cornerColor: Settings.data.general.forceBlackScreenCorners ? Colors.veilWallpaper : Colors.mSurface
    property real cornerRadius: Style.screenRadius
    property real cornerSize: Style.screenRadius

    // Top-left concave corner
    Canvas {
      anchors.top: parent.top
      anchors.left: parent.left
      width: parent.cornerSize
      height: parent.cornerSize
      antialiasing: true
      renderTarget: Canvas.FramebufferObject
      smooth: false

      onPaint: {
        const ctx = getContext("2d");
        if (!ctx)
          return;
        ctx.reset();
        ctx.clearRect(0, 0, width, height);

        ctx.fillStyle = parent.cornerColor;
        ctx.fillRect(0, 0, width, height);

        ctx.globalCompositeOperation = "destination-out";
        ctx.fillStyle = "#ffffff"; // nosd:raw-ok destination-out erase paint; only alpha matters
        ctx.beginPath();
        ctx.arc(width, height, parent.cornerRadius, 0, 2 * Math.PI);
        ctx.fill();
      }

      onWidthChanged: if (available)
                        requestPaint()
      onHeightChanged: if (available)
                         requestPaint()
    }

    // Top-right concave corner
    Canvas {
      anchors.top: parent.top
      anchors.right: parent.right
      width: parent.cornerSize
      height: parent.cornerSize
      antialiasing: true
      renderTarget: Canvas.FramebufferObject
      smooth: true

      onPaint: {
        const ctx = getContext("2d");
        if (!ctx)
          return;
        ctx.reset();
        ctx.clearRect(0, 0, width, height);

        ctx.fillStyle = parent.cornerColor;
        ctx.fillRect(0, 0, width, height);

        ctx.globalCompositeOperation = "destination-out";
        ctx.fillStyle = "#ffffff"; // nosd:raw-ok destination-out erase paint; only alpha matters
        ctx.beginPath();
        ctx.arc(0, height, parent.cornerRadius, 0, 2 * Math.PI);
        ctx.fill();
      }

      onWidthChanged: if (available)
                        requestPaint()
      onHeightChanged: if (available)
                         requestPaint()
    }

    // Bottom-left concave corner
    Canvas {
      anchors.bottom: parent.bottom
      anchors.left: parent.left
      width: parent.cornerSize
      height: parent.cornerSize
      antialiasing: true
      renderTarget: Canvas.FramebufferObject
      smooth: true

      onPaint: {
        const ctx = getContext("2d");
        if (!ctx)
          return;
        ctx.reset();
        ctx.clearRect(0, 0, width, height);

        ctx.fillStyle = parent.cornerColor;
        ctx.fillRect(0, 0, width, height);

        ctx.globalCompositeOperation = "destination-out";
        ctx.fillStyle = "#ffffff"; // nosd:raw-ok destination-out erase paint; only alpha matters
        ctx.beginPath();
        ctx.arc(width, 0, parent.cornerRadius, 0, 2 * Math.PI);
        ctx.fill();
      }

      onWidthChanged: if (available)
                        requestPaint()
      onHeightChanged: if (available)
                         requestPaint()
    }

    // Bottom-right concave corner
    Canvas {
      anchors.bottom: parent.bottom
      anchors.right: parent.right
      width: parent.cornerSize
      height: parent.cornerSize
      antialiasing: true
      renderTarget: Canvas.FramebufferObject
      smooth: true

      onPaint: {
        const ctx = getContext("2d");
        if (!ctx)
          return;
        ctx.reset();
        ctx.clearRect(0, 0, width, height);

        ctx.fillStyle = parent.cornerColor;
        ctx.fillRect(0, 0, width, height);

        ctx.globalCompositeOperation = "destination-out";
        ctx.fillStyle = "#ffffff"; // nosd:raw-ok destination-out erase paint; only alpha matters
        ctx.beginPath();
        ctx.arc(0, 0, parent.cornerRadius, 0, 2 * Math.PI);
        ctx.fill();
      }

      onWidthChanged: if (available)
                        requestPaint()
      onHeightChanged: if (available)
                         requestPaint()
    }
  }
}
