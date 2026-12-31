import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Wayland
import qs.Commons
import qs.Services.UI
import qs.Widgets

PopupWindow {
  id: root

  property string text: ""
  property var rows: null // Array of arrays for grid mode: [["col1", "col2"], ["row2col1", "row2col2"]]
  property bool isGridMode: rows !== null && Array.isArray(rows) && rows.length > 0
  property int columnCount: isGridMode && rows.length > 0 ? rows[0].length : 0
  property string direction: "auto" // "auto", "left", "right", "top", "bottom"
  property int margin: Style.marginXS // distance from target
  property int padding: Style.marginM
  property int gridPaddingVertical: Style.marginXS // extra vertical padding for grid mode
  property int delay: 0
  property int hideDelay: 0
  property int maxWidth: 340

  // Font scale calculation matching NText behavior
  readonly property real gridFontScale: {
    const baseScale = (tooltipText.family === Settings.data.ui.fontDefault ? Settings.data.ui.fontDefaultScale : Settings.data.ui.fontFixedScale);
    return baseScale * Style.uiScaleRatio;
  }

  // For measuring grid cell widths - must match actual NText font
  TextMetrics {
    id: cellMetrics
    font.family: tooltipText.family
    font.pointSize: Math.max(1, Style.fontSizeS * gridFontScale)
  }

  // For measuring grid row height - hidden NText matches actual grid items exactly
  NText {
    id: rowHeightMeasure
    visible: false
    text: "Ag"  // Characters with ascenders and descenders
    pointSize: Style.fontSizeS
    family: tooltipText.family
  }

  // Internal properties
  property Item targetItem: null
  property real anchorX: 0
  property real anchorY: 0
  property bool isPositioned: false
  property bool animatingOut: true
  property int screenWidth: 1920
  property int screenHeight: 1080
  property int screenX: 0
  property int screenY: 0
  property var targetScreen: null

  // Target rect in screen coordinates (shared taskbar anchor helper —
  // works for items in both the bar window and the fashion dock window)
  function targetScreenRect() {
    var rect = targetScreen ? PanelService.screenRectOf(targetItem, targetScreen) : null;
    if (rect) {
      return {
        "x": rect.x,
        "y": rect.y
      };
    }
    var abs = targetItem.mapToGlobal(0, 0);
    return {
      "x": abs.x - screenX,
      "y": abs.y - screenY
    };
  }

  // Arrow state: which edge of the NArrowRect carries the arrow, and where
  // along that edge the tip sits (coordinates relative to the window).
  property string _effectiveDirection: ""
  property real _arrowPosition: 0
  property real _bodyWidth: 0
  property real _bodyHeight: 0

  // Approximate line height of the tooltip font, used for DDE padding math.
  readonly property real _fontHeight: rowHeightMeasure.implicitHeight

  // DDE tooltip arrows point back at the target: a tooltip shown "above"
  // its target carries the arrow on its bottom edge, etc.
  function _arrowEdgeFor(direction) {
    switch (direction) {
    case "top":
      return "bottom";
    case "bottom":
      return "top";
    case "left":
      return "right";
    case "right":
      return "left";
    default:
      return "";
    }
  }

  visible: false
  color: "transparent"

  // Blur only the opaque body — without a client region niri's popups rule
  // blurs the whole surface rect and the arrow's transparent margins render
  // as a stray blurred band beside the card (NSurfaceRegion, NArrowRect).
  BackgroundEffect.blurRegion: tipBlurRegion.region
  NSurfaceRegion {
    id: tipBlurRegion
    trackedItem: arrowRect.bodyItem
    radius: arrowRect.radius
    activeWhen: Colors.blurActive
  }

  // Body size, set by the positioning code; the window adds a shadow
  // margin on every side (DESIGN §1.6, Style.popupShadowInset) and stays
  // click-through outside the body.
  property real bodyWidth: 0
  property real bodyHeight: 0
  readonly property int shadowInset: Style.popupShadowInset
  implicitWidth: bodyWidth + 2 * shadowInset
  implicitHeight: bodyHeight + 2 * shadowInset
  mask: Region {
    item: tooltipContainer
  }

  anchor.item: targetItem
  // anchorX/Y place the body; the compositor must not slide the window
  // (that would move the body by up to the inset).
  anchor.rect.x: anchorX - shadowInset
  anchor.rect.y: anchorY - shadowInset
  anchor.adjustment: PopupAdjustment.None

  // Timer for showing tooltip after delay
  Timer {
    id: showTimer
    interval: root.delay
    repeat: false
    onTriggered: {
      root.positionAndShow();
    }
  }

  // Timer for hiding tooltip after delay
  Timer {
    id: hideTimer
    interval: root.hideDelay
    repeat: false
    onTriggered: {
      root.startHideAnimation();
    }
  }

  // Show / hide (DESIGN §1.7 popover recipe): fade and scale out of the
  // arrow side on "snappy"; leave faster on "cssEaseOut" without overshoot.
  ParallelAnimation {
    id: showAnimation

    NAnim {
      target: tooltipContainer
      property: "opacity"
      from: 0.0
      to: 1.0
      duration: Style.motionPopupIn
      curve: "snappy"
    }
    NAnim {
      target: tooltipContainer
      property: "scale"
      from: Style.popupEnterScale
      to: 1.0
      duration: Style.motionPopupIn
      curve: "snappy"
    }
  }

  ParallelAnimation {
    id: hideAnimation

    NAnim {
      target: tooltipContainer
      property: "opacity"
      from: 1.0
      to: 0.0
      duration: Style.motionPopupOut
      curve: "cssEaseOut"
    }
    NAnim {
      target: tooltipContainer
      property: "scale"
      from: 1.0
      to: Style.popupExitScale
      duration: Style.motionPopupOut
      curve: "cssEaseOut"
    }

    onFinished: {
      root.completeHide();
    }
  }

  // Function to show tooltip (content can be string or array of arrays for grid mode)
  function show(target, content, customDirection, showDelay, fontFamily) {
    if (!target || !content || content === "" || (Array.isArray(content) && content.length === 0))
      return;

    root.delay = (showDelay === undefined) ? Style.tooltipDelayDock : showDelay;

    // Stop any running timers and animations
    hideTimer.stop();
    showTimer.stop();
    hideAnimation.stop();
    animatingOut = false;

    // If we're already showing for a different target, hide immediately
    if (visible && targetItem !== target) {
      hideImmediately();
    }

    // Set content based on type
    if (Array.isArray(content)) {
      rows = content;
      text = "";
    } else {
      // Convert \n to <br> for RichText format
      const processedText = content.replace(/\n/g, '<br>');
      text = processedText;
      rows = null;
    }

    targetItem = target;

    // Find the correct screen dimensions based on target's global position
    // Respect all screens positionning
    const targetGlobal = target.mapToGlobal(target.width / 2, target.height / 2);
    let foundScreen = false;
    for (let i = 0; i < Quickshell.screens.length; i++) {
      const s = Quickshell.screens[i];
      if (targetGlobal.x >= s.x && targetGlobal.x < s.x + s.width && targetGlobal.y >= s.y && targetGlobal.y < s.y + s.height) {
        screenWidth = s.width;
        screenHeight = s.height;
        screenX = s.x;
        screenY = s.y;
        targetScreen = s;
        foundScreen = true;
        break;
      }
    }
    if (!foundScreen) {
      Logger.w("Tooltip", "No screen found for target position!");
      targetScreen = null;
    }

    // Initialize animation state (hidden) — DDE tooltips don't scale
    tooltipContainer.opacity = 0.0;
    tooltipContainer.scale = 1.0;

    // Start show timer (will position and then make visible)
    showTimer.start();

    if (customDirection !== undefined) {
      direction = customDirection;
    } else {
      direction = "auto";
    }

    tooltipText.family = fontFamily ? fontFamily : Settings.data.ui.fontDefault;
  }

  // Calculate grid dimensions using measurements that match actual NText rendering
  function calculateGridSize() {
    if (!rows || rows.length === 0)
      return {
        width: 0,
        height: 0
      };

    const numCols = rows[0].length;
    const numRows = rows.length;
    let columnWidths = [];

    // Find max width for each column using TextMetrics
    for (let col = 0; col < numCols; col++) {
      let maxWidth = 0;
      for (let row = 0; row < numRows; row++) {
        cellMetrics.text = rows[row][col] || "";
        if (cellMetrics.width > maxWidth) {
          maxWidth = cellMetrics.width;
        }
      }
      columnWidths.push(maxWidth);
    }

    // Calculate total width: sum of columns + spacing between columns
    let totalWidth = 0;
    for (let i = 0; i < columnWidths.length; i++) {
      totalWidth += columnWidths[i];
    }
    totalWidth += (numCols - 1) * Style.marginM; // columnSpacing

    // Calculate total height using hidden NText for accurate row height
    const rowHeight = rowHeightMeasure.implicitHeight;
    const totalHeight = numRows * rowHeight;

    return {
      width: totalWidth,
      height: totalHeight
    };
  }

  // Function to position and display the tooltip
  function positionAndShow() {
    if (!targetItem || !targetItem.parent) {
      return;
    }

    // Calculate tooltip dimensions based on content mode
    let contentWidth, contentHeight;
    if (isGridMode) {
      const gridSize = calculateGridSize();
      contentWidth = gridSize.width;
      contentHeight = gridSize.height;
    } else {
      contentWidth = tooltipText.implicitWidth;
      contentHeight = tooltipText.implicitHeight;
    }

    const extraPad = isGridMode ? gridPaddingVertical : 0;
    // DDE TipsWidget: width ≈ text width + 6 × font height (capped)
    const horizontalPad = Math.min(_fontHeight * 6, maxWidth * 0.5);
    const tipWidth = Math.ceil(Math.min(contentWidth + horizontalPad, maxWidth));
    const tipHeight = Math.ceil(contentHeight + ((padding + extraPad) * 2));
    root._bodyWidth = tipWidth;
    root._bodyHeight = tipHeight;
    root.bodyWidth = tipWidth;
    root.bodyHeight = tipHeight;

    // Get target's position in screen coordinates
    var targetGlobal = targetScreenRect();
    const targetWidth = targetItem.width;
    const targetHeight = targetItem.height;

    var newAnchorX = 0;
    var newAnchorY = 0;

    if (direction === "auto") {
      // Calculate available space in each direction (screen-relative)
      const spaceLeft = targetGlobal.x;
      const spaceRight = screenWidth - (targetGlobal.x + targetWidth);
      const spaceTop = targetGlobal.y;
      const spaceBottom = screenHeight - (targetGlobal.y + targetHeight);

      // Try positions in order of available space
      const positions = [
              {
                "dir": "bottom",
                "space": spaceBottom,
                "x": (targetWidth - tipWidth) / 2,
                "y": targetHeight + margin,
                "fits": spaceBottom >= tipHeight + margin
              },
              {
                "dir": "top",
                "space": spaceTop,
                "x": (targetWidth - tipWidth) / 2,
                "y": -tipHeight - margin,
                "fits": spaceTop >= tipHeight + margin
              },
              {
                "dir": "right",
                "space": spaceRight,
                "x": targetWidth + margin,
                "y": (targetHeight - tipHeight) / 2,
                "fits": spaceRight >= tipWidth + margin
              },
              {
                "dir": "left",
                "space": spaceLeft,
                "x": -tipWidth - margin,
                "y": (targetHeight - tipHeight) / 2,
                "fits": spaceLeft >= tipWidth + margin
              }
            ];

      // Find first position that fits
      var selectedPosition = null;
      for (var i = 0; i < positions.length; i++) {
        if (positions[i].fits) {
          selectedPosition = positions[i];
          break;
        }
      }

      // If none fit perfectly
      if (!selectedPosition) {
        // Sort by available space and use position with most space
        positions.sort(function (a, b) {
          return b.space - a.space;
        });
        selectedPosition = positions[0];
      }

      newAnchorX = selectedPosition.x;
      newAnchorY = selectedPosition.y;
    } else {
      // Manual direction positioning
      switch (direction) {
      case "left":
        newAnchorX = -tipWidth - margin;
        newAnchorY = (targetHeight - tipHeight) / 2;
        break;
      case "right":
        newAnchorX = targetWidth + margin;
        newAnchorY = (targetHeight - tipHeight) / 2;
        break;
      case "top":
        newAnchorX = (targetWidth - tipWidth) / 2;
        newAnchorY = -tipHeight - margin;
        break;
      case "bottom":
        newAnchorX = (targetWidth - tipWidth) / 2;
        newAnchorY = targetHeight + margin;
        break;
      }
    }

    // Adjust horizontal position to keep tooltip on screen.
    // For top/bottom tooltips, always adjust horizontally (they don't overlap horizontally).
    // For left/right tooltips, check for overlap before adjusting to avoid landing on the target.
    const globalX = targetGlobal.x + newAnchorX;
    const effectiveDirection = direction === "auto" ? selectedPosition.dir : direction;
    const isHorizontalTooltip = (effectiveDirection === "top" || effectiveDirection === "bottom");

    if (globalX < 0) {
      const adjustedX = -targetGlobal.x + margin;
      if (isHorizontalTooltip) {
        newAnchorX = adjustedX;
      } else {
        const wouldOverlap = adjustedX < targetWidth && adjustedX + tipWidth > 0;
        if (!wouldOverlap)
          newAnchorX = adjustedX;
      }
    } else if (globalX + tipWidth > screenWidth) {
      const adjustedX = screenWidth - targetGlobal.x - tipWidth - margin;
      if (isHorizontalTooltip) {
        newAnchorX = adjustedX;
      } else {
        const wouldOverlap = adjustedX < targetWidth && adjustedX + tipWidth > 0;
        if (!wouldOverlap)
          newAnchorX = adjustedX;
      }
    }

    // Adjust vertical position to keep tooltip on screen.
    // For left/right tooltips, always adjust vertically (they don't overlap vertically).
    // For top/bottom tooltips, check for overlap before adjusting to avoid landing on the target.
    const globalY = targetGlobal.y + newAnchorY;
    const isVerticalTooltip = (effectiveDirection === "left" || effectiveDirection === "right");

    if (globalY < 0) {
      const adjustedY = -targetGlobal.y + margin;
      if (isVerticalTooltip) {
        newAnchorY = adjustedY;
      } else {
        const wouldOverlap = adjustedY < targetHeight && adjustedY + tipHeight > 0;
        if (!wouldOverlap)
          newAnchorY = adjustedY;
      }
    } else if (globalY + tipHeight > screenHeight) {
      const adjustedY = screenHeight - targetGlobal.y - tipHeight - margin;
      if (isVerticalTooltip) {
        newAnchorY = adjustedY;
      } else {
        const wouldOverlap = adjustedY < targetHeight && adjustedY + tipHeight > 0;
        if (!wouldOverlap)
          newAnchorY = adjustedY;
      }
    }

    // Arrow: the window grows by the arrow on the edge facing the target,
    // and the arrow tip points at the target's center.
    root._effectiveDirection = effectiveDirection;
    const arrowEdge = root._arrowEdgeFor(effectiveDirection);
    if (arrowEdge === "top" || arrowEdge === "bottom") {
      root.bodyWidth = tipWidth;
      root.bodyHeight = tipHeight + Style.popupArrowHeight;
      root._arrowPosition = targetWidth / 2 - newAnchorX;
    } else if (arrowEdge !== "") {
      root.bodyWidth = tipWidth + Style.popupArrowHeight;
      root.bodyHeight = tipHeight;
      root._arrowPosition = targetHeight / 2 - newAnchorY;
    } else {
      root.bodyWidth = tipWidth;
      root.bodyHeight = tipHeight;
      root._arrowPosition = tipWidth / 2;
    }

    // Apply position first (before making visible)
    // Use floor for negative values to push tooltip away from target
    anchorX = newAnchorX < 0 ? Math.floor(newAnchorX) : Math.round(newAnchorX);
    anchorY = newAnchorY < 0 ? Math.floor(newAnchorY) : Math.round(newAnchorY);
    isPositioned = true;

    // Now make visible and start animation
    root.visible = true;
    showAnimation.start();
  }

  // Function to hide tooltip
  function hide() {
    // Stop show timer if it's running
    showTimer.stop();

    // Stop hide timer if it's running
    hideTimer.stop();

    if (hideDelay > 0 && visible && !animatingOut) {
      hideTimer.start();
    } else {
      startHideAnimation();
    }
  }

  function startHideAnimation() {
    if (!visible || animatingOut)
      return;
    animatingOut = true;
    showAnimation.stop(); // Stop show animation if running
    hideAnimation.start();
  }

  function completeHide() {
    visible = false;
    animatingOut = false;
    text = "";
    rows = null;
    isPositioned = false;
    tooltipContainer.opacity = 1.0;
    tooltipContainer.scale = 1.0;
  }

  // Quick hide without delay or animation
  function hideImmediately() {
    showTimer.stop();
    hideTimer.stop();
    showAnimation.stop();
    hideAnimation.stop();
    animatingOut = false;
    completeHide();
  }

  // Update content function (supports both text and rows)
  function updateContent(newContent) {
    if (visible && targetItem) {
      if (Array.isArray(newContent)) {
        rows = newContent;
        text = "";
      } else {
        // Convert \n to <br> for RichText format
        const processedText = newContent.replace(/\n/g, '<br>');
        text = processedText;
        rows = null;
      }

      // Defer dimension recalculation to allow GridLayout to update
      Qt.callLater(updateContentDeferred);
    }
  }

  function updateContentDeferred() {
    if (!visible || !targetItem) {
      return;
    }

    // Recalculate dimensions based on content mode
    // Use calculateGridSize() for consistency with initial show
    let contentWidth, contentHeight;
    if (isGridMode) {
      const gridSize = calculateGridSize();
      contentWidth = gridSize.width;
      contentHeight = gridSize.height;
    } else {
      contentWidth = tooltipText.implicitWidth;
      contentHeight = tooltipText.implicitHeight;
    }

    const extraPad = isGridMode ? gridPaddingVertical : 0;
    const horizontalPad = Math.min(_fontHeight * 6, maxWidth * 0.5);
    const tipWidth = Math.ceil(Math.min(contentWidth + horizontalPad, maxWidth));
    const tipHeight = Math.ceil(contentHeight + ((padding + extraPad) * 2));
    root._bodyWidth = tipWidth;
    root._bodyHeight = tipHeight;
    const aEdge = root._arrowEdgeFor(root._effectiveDirection);
    if (aEdge === "top" || aEdge === "bottom") {
      root.bodyWidth = tipWidth;
      root.bodyHeight = tipHeight + Style.popupArrowHeight;
    } else if (aEdge !== "") {
      root.bodyWidth = tipWidth + Style.popupArrowHeight;
      root.bodyHeight = tipHeight;
    } else {
      root.bodyWidth = tipWidth;
      root.bodyHeight = tipHeight;
    }

    // Reposition based on current direction (screen-relative)
    // Round all values to avoid sub-pixel positioning issues with fractional scaling
    var targetGlobal = targetScreenRect();
    const targetWidth = targetItem.width;
    const targetHeight = targetItem.height;

    // Recalculate base anchor position (center on target for top/bottom, etc.)
    var newAnchorX = anchorX;
    var newAnchorY = anchorY;

    // Determine which direction the tooltip is currently positioned
    // and recalculate the centering for that direction
    var isHorizontalTooltip = false;
    var isVerticalTooltip = false;
    if (anchorY > targetHeight / 2) {
      // Tooltip is below target
      newAnchorX = (targetWidth - tipWidth) / 2;
      isHorizontalTooltip = true;
    } else if (anchorY < -tipHeight / 2) {
      // Tooltip is above target
      newAnchorX = (targetWidth - tipWidth) / 2;
      isHorizontalTooltip = true;
    } else if (anchorX > targetWidth / 2) {
      // Tooltip is to the right
      newAnchorY = (targetHeight - tipHeight) / 2;
      isVerticalTooltip = true;
    } else if (anchorX < -tipWidth / 2) {
      // Tooltip is to the left
      newAnchorY = (targetHeight - tipHeight) / 2;
      isVerticalTooltip = true;
    }

    // Adjust horizontal position to keep tooltip on screen if needed.
    const globalX = targetGlobal.x + newAnchorX;
    if (globalX < 0) {
      const adjustedX = -targetGlobal.x + margin;
      if (isHorizontalTooltip) {
        newAnchorX = adjustedX;
      } else {
        const wouldOverlap = adjustedX < targetWidth && adjustedX + tipWidth > 0;
        if (!wouldOverlap)
          newAnchorX = adjustedX;
      }
    } else if (globalX + tipWidth > screenWidth) {
      const adjustedX = screenWidth - targetGlobal.x - tipWidth - margin;
      if (isHorizontalTooltip) {
        newAnchorX = adjustedX;
      } else {
        const wouldOverlap = adjustedX < targetWidth && adjustedX + tipWidth > 0;
        if (!wouldOverlap)
          newAnchorX = adjustedX;
      }
    }

    // Adjust vertical position to keep tooltip on screen if needed.
    const globalY = targetGlobal.y + newAnchorY;
    if (globalY < 0) {
      const adjustedY = -targetGlobal.y + margin;
      if (isVerticalTooltip) {
        newAnchorY = adjustedY;
      } else {
        const wouldOverlap = adjustedY < targetHeight && adjustedY + tipHeight > 0;
        if (!wouldOverlap)
          newAnchorY = adjustedY;
      }
    } else if (globalY + tipHeight > screenHeight) {
      const adjustedY = screenHeight - targetGlobal.y - tipHeight - margin;
      if (isVerticalTooltip) {
        newAnchorY = adjustedY;
      } else {
        const wouldOverlap = adjustedY < targetHeight && adjustedY + tipHeight > 0;
        if (!wouldOverlap)
          newAnchorY = adjustedY;
      }
    }

    if (aEdge === "top" || aEdge === "bottom") {
      root._arrowPosition = targetWidth / 2 - newAnchorX;
    } else if (aEdge !== "") {
      root._arrowPosition = targetHeight / 2 - newAnchorY;
    }

    // Apply the new anchor positions
    // Use floor for negative values to push tooltip away from target
    anchorX = newAnchorX < 0 ? Math.floor(newAnchorX) : Math.round(newAnchorX);
    anchorY = newAnchorY < 0 ? Math.floor(newAnchorY) : Math.round(newAnchorY);

    // Force anchor update
    Qt.callLater(() => {
                   if (root.anchor && root.visible) {
                     root.anchor.updateAnchor();
                   }
                 });
  }

  // Backward compatibility alias
  function updateText(newText) {
    updateContent(newText);
  }

  // Reset function to clean up state
  function reset() {
    // Stop all timers and animations
    showTimer.stop();
    hideTimer.stop();
    showAnimation.stop();
    hideAnimation.stop();

    // Clear all state
    visible = false;
    animatingOut = false;
    text = "";
    rows = null;
    isPositioned = false;

    // Reset to defaults
    direction = "auto";
    delay = 0;
    hideDelay = 0;

    // Reset container state
    tooltipContainer.opacity = 1.0;
    tooltipContainer.scale = 1.0;
  }

  // Tooltip content container for animations
  Item {
    id: tooltipContainer
    anchors.fill: parent
    anchors.margins: root.shadowInset

    // Animation properties
    opacity: 1.0
    scale: 1.0
    // Grow out of the arrow, i.e. the side facing the target.
    transformOrigin: {
      switch (root._arrowEdgeFor(root._effectiveDirection)) {
      case "top":
        return Item.Top;
      case "bottom":
        return Item.Bottom;
      case "left":
        return Item.Left;
      case "right":
        return Item.Right;
      }
      return Item.Center;
    }

    // DDE TipsWidget: arrowed dark popup, white text (DESIGN §3.2)
    NArrowRect {
      id: arrowRect
      anchors.fill: parent
      radius: Style.radiusPopup
      arrowEdge: root._arrowEdgeFor(root._effectiveDirection)
      arrowPosition: root._arrowPosition
      fillColor: Colors.popupShell
      borderColor: Colors.borderShell
      borderWidth: Style.borderS
      shadow: Style.shadowPopup

      // Only show content when we have content
      visible: root.text !== "" || root.isGridMode

      // Content is placed inside the arrow-free body region
      Item {
        x: arrowRect.bodyRect.x
        y: arrowRect.bodyRect.y
        width: arrowRect.bodyRect.width
        height: arrowRect.bodyRect.height

        // Text content (default mode)
        NText {
          id: tooltipText
          visible: !root.isGridMode
          anchors.centerIn: parent
          anchors.margins: root.padding
          text: root.text
          pointSize: Style.fontSizeS
          family: Settings.data.ui.fontFixed
          color: Colors.onShell
          horizontalAlignment: Text.AlignHCenter
          verticalAlignment: Text.AlignVCenter
          wrapMode: Text.WordWrap
          width: Math.min(implicitWidth, Math.max(1, root.maxWidth - root._fontHeight * 6))
          richTextEnabled: true
        }

        // Grid content (grid mode)
        GridLayout {
          id: gridContent
          visible: root.isGridMode
          anchors.centerIn: parent
          columns: root.columnCount
          rowSpacing: 0
          columnSpacing: Style.marginM

          Repeater {
            model: root.isGridMode ? [].concat.apply([], root.rows) : []

            NText {
              text: modelData
              pointSize: Style.fontSizeS
              family: tooltipText.family
              color: Colors.onShell
              Layout.preferredHeight: rowHeightMeasure.implicitHeight
            }
          }
        }
      }
    }
  }

  Component.onCompleted: {
    reset();
  }

  Component.onDestruction: {
    reset();
  }
}
