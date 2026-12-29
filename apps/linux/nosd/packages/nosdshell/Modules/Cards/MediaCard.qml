import QtQuick
import QtQuick.Controls
import QtQuick.Effects
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Media
import qs.Services.UI
import qs.Widgets
import qs.Widgets.AudioSpectrum

NBox {
  id: root

  // Track whether we have an active media player
  readonly property bool hasActivePlayer: MediaService.currentPlayer && MediaService.canPlay

  // SpectrumService registration for visualizer.
  //
  // Registration is what starts cava (SpectrumService runs the process while
  // any component is registered), so it must follow what can actually be seen:
  // the card lives in the control centre, which is instantiated at startup and
  // kept alive while hidden, so registering on Component.onCompleted pinned a
  // cava subprocess to a card nobody had opened. `visible` is the effective
  // visibility (own and ancestors'), which is the state the card is painted in.
  // The gate is visibility only, never "a player is playing": a browser or any
  // other non-MPRIS audio source must still get a live visualizer.
  readonly property bool needsSpectrum: Settings.data.audio.visualizerType !== "" && Settings.data.audio.visualizerType !== "none"
  readonly property bool spectrumActive: root.visible && root.needsSpectrum

  onSpectrumActiveChanged: {
    if (root.spectrumActive) {
      SpectrumService.registerComponent("mediacard");
    } else {
      SpectrumService.unregisterComponent("mediacard");
    }
  }

  Component.onCompleted: {
    if (root.spectrumActive) {
      SpectrumService.registerComponent("mediacard");
    }
    updateCachedWallpaper();
  }

  Component.onDestruction: {
    SpectrumService.unregisterComponent("mediacard");
  }

  property string wallpaper: WallpaperService.getWallpaper(screen.name)
  property string cachedWallpaper: ""

  // External state management
  Connections {
    target: WallpaperService
    function onWallpaperChanged(screenName, path) {
      if (screenName === screen.name) {
        wallpaper = path;
        updateCachedWallpaper();
      }
    }
  }

  function updateCachedWallpaper() {
    // Handle solid color mode - no wallpaper to cache
    if (Settings.data.wallpaper.useSolidColor || WallpaperService.isSolidColorPath(wallpaper)) {
      cachedWallpaper = "";
      return;
    }

    if (!wallpaper) {
      cachedWallpaper = "";
      return;
    }

    if (!ImageCacheService.initialized) {
      cachedWallpaper = wallpaper;
      return;
    }

    ImageCacheService.getThumbnail(wallpaper, function (cachedPath, success) {
      if (!root)
        return;
      cachedWallpaper = success ? cachedPath : wallpaper;
    });
  }

  // Wrapper - rounded rect clipper
  Item {
    anchors.fill: parent
    layer.enabled: true
    layer.smooth: true
    layer.effect: MultiEffect {
      maskEnabled: true
      maskThresholdMin: 0.95
      maskSpreadAtMin: 0.15
      maskSource: ShaderEffectSource {
        sourceItem: Rectangle {
          width: root.width
          height: root.height
          radius: Style.radiusPopup
          color: "white" // nosd:raw-ok mask alpha source; only opacity is sampled
        }
      }
    }

    // Solid color background (always present as base layer)
    Rectangle {
      anchors.fill: parent
      color: Settings.data.wallpaper.useSolidColor ? Settings.data.wallpaper.solidColor : Colors.mSurface
    }

    // Background image that covers everything
    Image {
      id: bgImage
      readonly property int dim: Math.round(256 * Style.uiScaleRatio)
      anchors.fill: parent
      visible: source.toString() !== ""
      source: MediaService.trackArtUrl || (Settings.data.wallpaper.enabled && !Settings.data.wallpaper.useSolidColor ? root.cachedWallpaper : "")
      sourceSize: Qt.size(dim, dim)
      fillMode: Image.PreserveAspectCrop
      layer.enabled: true
      layer.smooth: true
      layer.effect: MultiEffect {
        blurEnabled: true
        blurMax: 8
        blur: 0.33
      }
    }

    // Readability veil over the blurred cover: constant black so the white
    // ink stays readable in the light theme too (a theme-flipping surface
    // color washed the cover out to white-on-white there).
    Rectangle {
      anchors.fill: parent
      color: Colors.veilWallpaper
      opacity: 0.65
      radius: Style.radiusPopup
    }

    // Border
    Rectangle {
      anchors.fill: parent
      color: "transparent"
      border.color: Style.boxBorderColor
      border.width: Style.borderS
      radius: Style.radiusPopup
    }

    // Background visualizer on top of the artwork
    Loader {
      anchors.fill: parent
      active: root.visible && Settings.data.audio.visualizerType !== "" && Settings.data.audio.visualizerType !== "none"

      sourceComponent: {
        switch (Settings.data.audio.visualizerType) {
        case "linear":
          return linearComponent;
        case "mirrored":
          return mirroredComponent;
        case "wave":
          return waveComponent;
        default:
          return null;
        }
      }

      Component {
        id: linearComponent
        NLinearSpectrum {
          anchors.fill: parent
          values: SpectrumService.values
          fillColor: Colors.mPrimary
          opacity: 0.8
          mirrored: Settings.data.audio.spectrumMirrored
        }
      }

      Component {
        id: mirroredComponent
        NMirroredSpectrum {
          anchors.fill: parent
          values: SpectrumService.values
          fillColor: Colors.mPrimary
          opacity: 0.8
          mirrored: Settings.data.audio.spectrumMirrored
        }
      }

      Component {
        id: waveComponent
        NWaveSpectrum {
          anchors.fill: parent
          values: SpectrumService.values
          fillColor: Colors.mPrimary
          opacity: 0.8
          mirrored: Settings.data.audio.spectrumMirrored
        }
      }
    }
  }

  // Player selector
  Rectangle {
    id: playerSelectorButton
    anchors.top: parent.top
    anchors.left: parent.left
    anchors.right: parent.right
    anchors.topMargin: Style.marginXS
    anchors.leftMargin: Style.marginM
    anchors.rightMargin: Style.marginM
    height: Style.baseWidgetSize
    visible: MediaService.getAvailablePlayers().length > 1
    radius: Style.radiusPopup
    color: "transparent"

    property var currentPlayer: MediaService.getAvailablePlayers()[MediaService.selectedPlayerIndex]

    RowLayout {
      anchors.fill: parent
      spacing: Style.marginS

      NIcon {
        icon: "caret-down"
        pointSize: Style.fontSizeXXL
        color: Colors.mOnSurfaceVariant
      }

      NText {
        text: playerSelectorButton.currentPlayer ? playerSelectorButton.currentPlayer.identity : ""
        pointSize: Style.fontSizeXS
        color: Colors.mOnSurfaceVariant
        Layout.fillWidth: true
      }
    }

    MouseArea {
      id: playerSelectorMouseArea
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor

      onClicked: {
        var menuItems = [];
        var players = MediaService.getAvailablePlayers();
        for (var i = 0; i < players.length; i++) {
          menuItems.push({
                           "label": players[i].identity,
                           "action": i.toString(),
                           "icon": "disc",
                           "enabled": true,
                           "visible": true
                         });
        }
        playerContextMenu.model = menuItems;
        playerContextMenu.openAtItem(playerSelectorButton, playerSelectorButton.width - playerContextMenu.width, playerSelectorButton.height);
      }
    }

    NContextMenu {
      id: playerContextMenu
      parent: root
      width: 200 // nosd:raw-ok wider than menuWidth so long player names fit
      verticalPolicy: ScrollBar.AlwaysOff

      onTriggered: function (action) {
        var index = parseInt(action);
        if (!isNaN(index)) {
          MediaService.switchToPlayer(index);
        }
      }
    }
  }

  // Content container that adjusts for player selector
  Item {
    anchors.fill: parent
    anchors.topMargin: playerSelectorButton.visible ? (playerSelectorButton.height + Style.marginXS + Style.marginM) : Style.marginM
    anchors.leftMargin: Style.marginM
    anchors.rightMargin: Style.marginM
    anchors.bottomMargin: Style.marginM

    // No media player detected - centred disc placeholder with a line of text
    // under it, so the empty state says what is missing instead of leaving a
    // bare grey record (DESIGN §3.5.2, §1.10 empty states).
    Column {
      anchors.centerIn: parent
      spacing: Style.marginS
      visible: !root.hasActivePlayer && SpectrumService.isIdle

      NIcon {
        anchors.horizontalCenter: parent.horizontalCenter
        icon: "disc"
        pointSize: Style.fontSizeXXXL * 3
        color: Colors.mOnSurfaceVariant
        opacity: 1.0
      }

      NText {
        anchors.horizontalCenter: parent.horizontalCenter
        text: I18n.tr("media.card-no-media")
        pointSize: Style.fontSizeS
        color: Colors.onShellTertiary
      }
    }

    // MediaPlayer Main Content - use Loader for performance
    Loader {
      id: mainLoader
      anchors.fill: parent
      active: root.hasActivePlayer

      sourceComponent: Item {
        Layout.fillWidth: true
        Layout.fillHeight: true

        // Exceptionaly we put shadow on text and controls to ease readability
        NDropShadow {
          anchors.fill: main
          source: main
          autoPaddingEnabled: true
          // Legibility halo around the text, not an elevation shadow: one
          // layer, centred, at the general blur radius.
          shadow: ({
                     "blur": Style.shadowBlurMax,
                     "x": 0,
                     "y": 0,
                     "color": Settings.data.colorSchemes.darkMode ? Qt.alpha(Colors.mShadow, 0.9) : Qt.alpha(Colors.onWallpaper, 0.9)
                   })
        }

        ColumnLayout {
          id: main
          anchors.fill: parent
          spacing: Style.marginS

          // Spacer to push content down
          Item {
            Layout.preferredHeight: Style.marginM
          }

          // Metadata
          ColumnLayout {
            id: metadata
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignLeft
            spacing: Style.marginXS

            NText {
              visible: MediaService.trackTitle !== ""
              text: MediaService.trackTitle
              pointSize: Style.fontSizeL
              font.weight: Style.fontWeightBold
              elide: Text.ElideRight
              wrapMode: Text.Wrap
              maximumLineCount: 2
              Layout.fillWidth: true
            }

            NText {
              visible: MediaService.trackArtist !== ""
              text: MediaService.trackArtist
              color: Colors.mSecondary
              pointSize: Style.fontSizeS
              elide: Text.ElideRight
              Layout.fillWidth: true
            }

            NText {
              visible: MediaService.trackAlbum !== ""
              text: MediaService.trackAlbum
              color: Colors.mOnSurfaceVariant
              pointSize: Style.fontSizeM
              elide: Text.ElideRight
              Layout.fillWidth: true
            }
          }

          // Progress slider
          Item {
            id: progressWrapper
            visible: (MediaService.currentPlayer && MediaService.trackLength > 0)
            Layout.fillWidth: true
            height: Style.baseWidgetSize * 0.5

            property real localSeekRatio: -1
            property real lastSentSeekRatio: -1
            property real seekEpsilon: 0.01
            property real progressRatio: {
              if (!MediaService.currentPlayer || MediaService.trackLength <= 0)
                return 0;
              const r = MediaService.currentPosition / MediaService.trackLength;
              if (isNaN(r) || !isFinite(r))
                return 0;
              return Math.max(0, Math.min(1, r));
            }
            property real effectiveRatio: (MediaService.isSeeking && localSeekRatio >= 0) ? Math.max(0, Math.min(1, localSeekRatio)) : progressRatio

            Timer {
              id: seekDebounce
              interval: 75
              repeat: false
              onTriggered: {
                if (MediaService.isSeeking && progressWrapper.localSeekRatio >= 0) {
                  const next = Math.max(0, Math.min(1, progressWrapper.localSeekRatio));
                  if (progressWrapper.lastSentSeekRatio < 0 || Math.abs(next - progressWrapper.lastSentSeekRatio) >= progressWrapper.seekEpsilon) {
                    MediaService.seekByRatio(next);
                    progressWrapper.lastSentSeekRatio = next;
                  }
                }
              }
            }

            NSlider {
              id: progressSlider
              anchors.fill: parent
              from: 0
              to: 1
              stepSize: 0
              snapAlways: false
              enabled: MediaService.trackLength > 0 && MediaService.canSeek

              onMoved: {
                progressWrapper.localSeekRatio = value;
                seekDebounce.restart();
              }
              onPressedChanged: {
                if (pressed) {
                  MediaService.isSeeking = true;
                  progressWrapper.localSeekRatio = value;
                  MediaService.seekByRatio(value);
                  progressWrapper.lastSentSeekRatio = value;
                } else {
                  seekDebounce.stop();
                  MediaService.seekByRatio(value);
                  MediaService.isSeeking = false;
                  progressWrapper.localSeekRatio = -1;
                  progressWrapper.lastSentSeekRatio = -1;
                }
              }
            }

            Binding {
              target: progressSlider
              property: "value"
              value: progressWrapper.progressRatio
              when: !MediaService.isSeeking
            }
          }

          // Spacer to push media controls down
          Item {
            Layout.preferredHeight: Style.marginL
          }

          // Media controls
          RowLayout {
            spacing: Style.marginS
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignHCenter

            NIconButton {
              icon: "media-prev"
              visible: MediaService.canGoPrevious
              onClicked: MediaService.canGoPrevious ? MediaService.previous() : {}
            }

            NIconButton {
              icon: MediaService.isPlaying ? "media-pause" : "media-play"
              visible: (MediaService.canPlay || MediaService.canPause)
              onClicked: (MediaService.canPlay || MediaService.canPause) ? MediaService.playPause() : {}
            }

            NIconButton {
              icon: "media-next"
              visible: MediaService.canGoNext
              onClicked: MediaService.canGoNext ? MediaService.next() : {}
            }
          }
        }
      }
    }
  }
}
