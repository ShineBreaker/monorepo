import QtQuick
import QtQuick.Shapes
import qs.Commons
import qs.Services.UI
import qs.Widgets

/**
* AllBackgrounds - Unified Shape container for all bar and panel backgrounds
*
* Unified shadow system. This component contains a single Shape
* with multiple ShapePath children (one for bar, one for each panel type).
*
* Benefits:
* - Single GPU-accelerated rendering pass for all backgrounds
* - Unified shadow system (one MultiEffect for everything)
*/
Item {
  id: root
  objectName: "allBackgrounds"

  // Reference Bar
  required property var bar

  // Reference to MainScreen (for panel access)
  required property var windowRoot

  // Panel slots default to the maskShell semantic token (DESIGN §1.2): its
  // alpha is the final alpha, so those panels render via ownBackgroundAlpha
  // outside the effectivePanelOpacity layer. The bar keeps the opaque scheme
  // surface + opacity-layer treatment (efficient mode alone uses maskShell).
  // Efficient (taskbar) mode: the bar gets its own layer so the maskShell
  // alpha isn't double-multiplied by the panel opacity layer
  readonly property bool efficientMode: Settings.data.dock.mode === "efficient"

  // Debug access: expose the own-alpha PanelBackground slots so
  // DebugService.dumpBackgroundChain can read assignedPanel/isRenderable
  // without guessing at children[] indices.
  property alias ownAlphaSlot0: ownAlphaSlot0
  property alias ownAlphaSlot1: ownAlphaSlot1
  property alias unifiedSlot0: unifiedSlot0
  property alias unifiedSlot1: unifiedSlot1

  anchors.fill: parent

  // Unified background container
  Item {
    anchors.fill: parent

    // When not using separate bar opacity, use unified approach (original behavior)
    Item {
      id: unifiedLayer
      anchors.fill: parent
      visible: !Settings.data.bar.useSeparateOpacity && !root.efficientMode

      // Only paint when this branch really has something on screen: the
      // status bar (including its auto-hide fade-out tail) or a panel slot.
      // Otherwise the layer kept a full-screen FBO alive per screen even in
      // fashion mode where the status bar is disabled.
      readonly property bool hasActiveContent: visible && (_barNeedsPaint || unifiedSlot0.assignedPanel !== null || unifiedSlot1.assignedPanel !== null)
      readonly property bool _barNeedsPaint: root.bar !== null && root.windowRoot && root.windowRoot.barShouldShow && (!root.bar.effectivelyHidden || unifiedBarBackground.opacityFactor > 0)

      // Enable layer caching only while there is content and group opacity is
      // actually needed (opacity >= 0.999 renders the shape directly; the
      // shadow samples the shape, not this wrapper).
      layer.enabled: hasActiveContent && opacity < 0.999
      opacity: Style.effectivePanelOpacity

      Shape {
        id: unifiedBackgroundsShape
        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer
        asynchronous: true
        enabled: false
        // Gate on the slots so an emptied shape stops painting with the same
        // synchronous update as the panel hide — an asynchronous Shape can
        // otherwise keep compositing its last tessellated geometry (a ghost
        // rect) until a frame the render loop may starve on arrives.
        visible: unifiedLayer.hasActiveContent

        Component.onCompleted: {
          Logger.d("AllBackgrounds", "AllBackgrounds initialized");
        }

        /**
        *  Bar
        */
        BarBackground {
          id: unifiedBarBackground
          bar: root.bar
          shapeContainer: unifiedBackgroundsShape
          windowRoot: root.windowRoot
          backgroundColor: Colors.mSurface
        }

        /**
        *  Panel Background Slots
        *  Only 2 slots needed: one for currently open/opening panel, one for closing panel
        */

        // Slot 0: Currently open/opening panel
        PanelBackground {
          id: unifiedSlot0
          assignedPanel: {
            var p = PanelService.backgroundSlotAssignments[0];
            // Only render if this panel belongs to this screen
            return (p && !p.ownBackgroundAlpha && p.screen?.name === root.windowRoot.screen?.name) ? p : null;
          }
          shapeContainer: unifiedBackgroundsShape
          defaultBackgroundColor: Colors.maskShell
        }

        // Slot 1: Closing panel (during transitions)
        PanelBackground {
          id: unifiedSlot1
          assignedPanel: {
            var p = PanelService.backgroundSlotAssignments[1];
            // Only render if this panel belongs to this screen
            return (p && !p.ownBackgroundAlpha && p.screen?.name === root.windowRoot.screen?.name) ? p : null;
          }
          shapeContainer: unifiedBackgroundsShape
          defaultBackgroundColor: Colors.maskShell
        }
      }

      // Apply shadow to the unified backgrounds. A panel may carry its own
      // descriptor (edge sheets use Style.shadowControlCenter, DESIGN §3.5.1);
      // `shadow: null` falls back to the general shadow settings.
      NDropShadow {
        anchors.fill: parent
        source: unifiedBackgroundsShape
        visible: unifiedLayer.hasActiveContent

        readonly property var shadow: {
          var p = PanelService.backgroundSlotAssignments[0];
          var c = PanelService.backgroundSlotAssignments[1];
          var own = (p && p.screen?.name === root.windowRoot.screen?.name) ? p.panelShadow : undefined;
          if (own === undefined)
            own = (c && c.screen?.name === root.windowRoot.screen?.name) ? c.panelShadow : undefined;
          return own !== undefined ? own : null;
        }
      }
    }

    // When using separate bar opacity (or efficient mode), separate the rendering
    Item {
      id: separateLayer
      anchors.fill: parent
      visible: Settings.data.bar.useSeparateOpacity || root.efficientMode

      // Panel backgrounds with panel opacity
      Item {
        id: panelLayer
        anchors.fill: parent
        // Gate on the slots so an emptied panel background stops painting
        // (shape and shadow together) with the same synchronous update as
        // the panel hide — see the arrow-popup branch note below.
        visible: panelSlot0.assignedPanel !== null || panelSlot1.assignedPanel !== null
        readonly property bool hasActiveContent: separateLayer.visible && visible

        layer.enabled: hasActiveContent && opacity < 0.999
        opacity: Style.effectivePanelOpacity

        Shape {
          id: panelBackgroundsShape
          anchors.fill: parent
          visible: panelLayer.hasActiveContent
          preferredRendererType: Shape.CurveRenderer
          asynchronous: true
          enabled: false

          /**
          *  Panel Background Slots
          *  Only 2 slots needed: one for currently open/opening panel, one for closing panel
          */

          // Slot 0: Currently open/opening panel
          PanelBackground {
            id: panelSlot0
            assignedPanel: {
              var p = PanelService.backgroundSlotAssignments[0];
              // Only render if this panel belongs to this screen
              return (p && !p.ownBackgroundAlpha && p.screen?.name === root.windowRoot.screen?.name) ? p : null;
            }
            shapeContainer: panelBackgroundsShape
            defaultBackgroundColor: Colors.maskShell
          }

          // Slot 1: Closing panel (during transitions)
          PanelBackground {
            id: panelSlot1
            assignedPanel: {
              var p = PanelService.backgroundSlotAssignments[1];
              // Only render if this panel belongs to this screen
              return (p && !p.ownBackgroundAlpha && p.screen?.name === root.windowRoot.screen?.name) ? p : null;
            }
            shapeContainer: panelBackgroundsShape
            defaultBackgroundColor: Colors.maskShell
          }
        }

        // Apply shadow to the panel backgrounds. A panel may carry its own
        // descriptor (edge sheets use Style.shadowControlCenter, DESIGN
        // §3.5.1) so it gets a dedicated shadow pass, because a MultiEffect
        // shadow applies to the whole source layer.
        NDropShadow {
          anchors.fill: parent
          source: panelBackgroundsShape
          visible: panelLayer.hasActiveContent

          readonly property var shadow: {
            var p = PanelService.backgroundSlotAssignments[0];
            var c = PanelService.backgroundSlotAssignments[1];
            var own = (p && p.screen?.name === root.windowRoot.screen?.name) ? p.panelShadow : undefined;
            if (own === undefined)
              own = (c && c.screen?.name === root.windowRoot.screen?.name) ? c.panelShadow : undefined;
            return own !== undefined ? own : null;
          }
        }
      }

      // Bar background with separate opacity
      Item {
        id: barLayer
        anchors.fill: parent
        // Efficient mode slides the placeholder off-screen; non-efficient
        // auto-hide fades its path alpha, so keep painting through the fade.
        readonly property bool hasActiveContent: separateLayer.visible && root.bar !== null && root.windowRoot && root.windowRoot.barShouldShow && (root.efficientMode ? (root.bar.x + root.bar.width > 0 && root.bar.x < root.width && root.bar.y + root.bar.height > 0 && root.bar.y < root.height) : (!root.bar.effectivelyHidden || separateBarBackground.opacityFactor > 0))

        // Efficient mode has opacity 1 and no shadow, so the full-screen
        // layer is pure waste there; skip it when opacity is already 1 too.
        layer.enabled: hasActiveContent && !root.efficientMode && opacity < 0.999
        opacity: root.efficientMode ? 1.0 : Style.effectiveBarOpacity

        Shape {
          id: barBackgroundShape
          anchors.fill: parent
          visible: barLayer.hasActiveContent
          preferredRendererType: Shape.CurveRenderer
          asynchronous: true
          enabled: false

          BarBackground {
            id: separateBarBackground
            bar: root.bar
            shapeContainer: barBackgroundShape
            windowRoot: root.windowRoot
            backgroundColor: root.efficientMode ? Colors.maskShell : Colors.mSurface
          }
        }

        // No shadow on the efficient-mode taskbar (DESIGN §3.1.3)
        NDropShadow {
          anchors.fill: parent
          source: barBackgroundShape
          visible: barLayer.hasActiveContent && !root.efficientMode
        }
      }
    }

    // Panels whose background color already carries its final alpha
    // (maskShell-style edge sheets) render outside the effectivePanelOpacity
    // layer — same treatment as the efficient-mode bar, otherwise the alpha
    // would be multiplied twice.
    Item {
      id: ownAlphaLayer
      anchors.fill: parent
      visible: ownAlphaSlot0.assignedPanel !== null || ownAlphaSlot1.assignedPanel !== null

      Shape {
        id: ownAlphaPanelShape
        visible: ownAlphaLayer.visible
        objectName: "ownAlphaPanelShape"
        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer
        asynchronous: true
        enabled: false

        // Slot 0: Currently open/opening panel
        PanelBackground {
          id: ownAlphaSlot0
          assignedPanel: {
            var p = PanelService.backgroundSlotAssignments[0];
            return (p && p.ownBackgroundAlpha && p.screen?.name === root.windowRoot.screen?.name) ? p : null;
          }
          shapeContainer: ownAlphaPanelShape
          defaultBackgroundColor: Colors.maskShell
        }

        // Slot 1: Closing panel (during transitions)
        PanelBackground {
          id: ownAlphaSlot1
          assignedPanel: {
            var p = PanelService.backgroundSlotAssignments[1];
            return (p && p.ownBackgroundAlpha && p.screen?.name === root.windowRoot.screen?.name) ? p : null;
          }
          shapeContainer: ownAlphaPanelShape
          defaultBackgroundColor: Colors.maskShell
        }
      }

      NDropShadow {
        anchors.fill: parent
        source: ownAlphaPanelShape
        visible: ownAlphaLayer.visible

        readonly property var shadow: {
          var p = PanelService.backgroundSlotAssignments[0];
          var c = PanelService.backgroundSlotAssignments[1];
          var own = (p && p.screen?.name === root.windowRoot.screen?.name) ? p.panelShadow : undefined;
          if (own === undefined)
            own = (c && c.screen?.name === root.windowRoot.screen?.name) ? c.panelShadow : undefined;
          return own !== undefined ? own : null;
        }
      }
    }

    // DDE arrow popups (DESIGN §3.2 DockPopupWindow): rendered outside the
    // panel-opacity layer so the popupShell alpha is not multiplied by
    // Style.effectivePanelOpacity, with their own shadowPopup shadow.
    Item {
      id: arrowPopupLayer
      anchors.fill: parent
      // When the last slot detaches, hide the whole branch synchronously
      // with the panel hide. Without the gate, the asynchronous Shape can
      // keep compositing its last tessellated arrow path — a black ghost
      // rect — until a frame the render loop may starve on arrives.
      visible: arrowSlot0.assignedPanel !== null || arrowSlot1.assignedPanel !== null

      // One Shape per slot, faded by item opacity. Baking the panel opacity
      // into the ShapePath colours forced an asynchronous path re-sync on
      // every animation frame, so the body trailed the content: it lingered
      // after the content had faded out (visible in motion.sh close bursts).
      // Item opacity is applied by the scene graph with no re-sync.
      Item {
        id: arrowPopupShape
        anchors.fill: parent
        visible: arrowPopupLayer.visible

        Shape {
          anchors.fill: parent
          preferredRendererType: Shape.CurveRenderer
          asynchronous: true
          enabled: false
          opacity: arrowSlot0._fade

          // Slot 0: Currently open/opening panel
          ArrowPanelBackground {
            id: arrowSlot0
            assignedPanel: {
              var p = PanelService.backgroundSlotAssignments[0];
              return (p && p.screen?.name === root.windowRoot.screen?.name) ? p : null;
            }
            shapeContainer: arrowPopupShape
          }
        }

        Shape {
          anchors.fill: parent
          preferredRendererType: Shape.CurveRenderer
          asynchronous: true
          enabled: false
          opacity: arrowSlot1._fade

          // Slot 1: Closing panel (during transitions)
          ArrowPanelBackground {
            id: arrowSlot1
            assignedPanel: {
              var p = PanelService.backgroundSlotAssignments[1];
              return (p && p.screen?.name === root.windowRoot.screen?.name) ? p : null;
            }
            shapeContainer: arrowPopupShape
          }
        }

        // Top-edge highlight (DESIGN §1.6), fading with the slot's body
        NTopHighlight {
          x: arrowSlot0.boxX + _body.x
          y: arrowSlot0.boxY + _body.y
          opacity: arrowSlot0._fade
          visible: arrowSlot0.isRenderable && color.a > 0
          boxWidth: arrowSlot0.boxWidth
          boxHeight: arrowSlot0.boxHeight
          arrowEdge: arrowSlot0.arrowH > 0 ? arrowSlot0.arrowEdge : ""
          arrowPosition: arrowSlot0.arrowTip
          arrowWidth: arrowSlot0.arrowW
          arrowHeight: arrowSlot0.arrowH
        }

        // Top-edge highlight (DESIGN §1.6), fading with the slot's body
        NTopHighlight {
          x: arrowSlot1.boxX + _body.x
          y: arrowSlot1.boxY + _body.y
          opacity: arrowSlot1._fade
          visible: arrowSlot1.isRenderable && color.a > 0
          boxWidth: arrowSlot1.boxWidth
          boxHeight: arrowSlot1.boxHeight
          arrowEdge: arrowSlot1.arrowH > 0 ? arrowSlot1.arrowEdge : ""
          arrowPosition: arrowSlot1.arrowTip
          arrowWidth: arrowSlot1.arrowW
          arrowHeight: arrowSlot1.arrowH
        }
      }

      NDropShadow {
        anchors.fill: parent
        source: arrowPopupShape
        shadow: Style.shadowPopup
        visible: arrowPopupLayer.visible
      }
    }
  }
}
