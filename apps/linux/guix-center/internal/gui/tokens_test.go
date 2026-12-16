// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"testing"

	"github.com/egoist/mygo/style"
)

func TestSpacingTokens4pxGridAndGestaltOrder(t *testing.T) {
	grid4 := map[string]int{
		"space0":           space0,
		"space1":           space1,
		"space2":           space2,
		"space3":           space3,
		"space4":           space4,
		"space5":           space5,
		"space6":           space6,
		"space8":           space8,
		"minHeightControl": minHeightControl,
		"minHeightTreeRow": minHeightTreeRow,
		"minHeightRow":     minHeightRow,
		"sidebarWidth":     sidebarWidth,
		"drawerWidth":      drawerWidth,
		"prefLabelWidth":   prefLabelWidth,
		"treeIndentBase":   treeIndentBase,
		"treeIndentStep":   treeIndentStep,
	}
	for name, v := range grid4 {
		if v%4 != 0 {
			t.Errorf("%s = %d, want multiple of 4", name, v)
		}
	}
	if spaceSeg != 2 {
		t.Errorf("spaceSeg = %d, want 2", spaceSeg)
	}
	if !(segGap < gapAtom && gapAtom < gapTight && gapTight < cardGap &&
		cardGap < cardPadding && cardPadding < sectionGap && sectionGap < pagePadding &&
		pagePadding < padEmptyY) {
		t.Errorf("gestalt spacing order violated: seg=%d atom=%d tight=%d cardGap=%d cardPad=%d sec=%d page=%d empty=%d",
			segGap, gapAtom, gapTight, cardGap, cardPadding, sectionGap, pagePadding, padEmptyY)
	}
	if !(gapHeading < sectionGap) {
		t.Errorf("gapHeading (%d) must be strictly smaller than sectionGap (%d)", gapHeading, sectionGap)
	}
	if !(padInset < cardPadding) {
		t.Errorf("padInset (%d) must be strictly smaller than cardPadding (%d)", padInset, cardPadding)
	}
}

func TestTypographyScaleStrictOrder(t *testing.T) {
	scale := []int{
		fontDisplay,
		fontPageTitle,
		fontMetric,
		fontSection,
		fontDialogTitle,
		fontCardTitle,
		fontBody,
		fontLabel,
		fontCaption,
	}
	for i := 1; i < len(scale); i++ {
		if scale[i-1] <= scale[i] {
			t.Errorf("typography scale not strictly decreasing at %d: %d <= %d", i, scale[i-1], scale[i])
		}
	}
	if fontCaption < 11 {
		t.Errorf("fontCaption = %d, minimum allowed is 11", fontCaption)
	}
	if !(iconXS < iconSM && iconSM < iconMD && iconMD < iconLG) {
		t.Errorf("icon scale order violated: %d, %d, %d, %d", iconXS, iconSM, iconMD, iconLG)
	}
}

func TestRadiusScaleAndConcentricNesting(t *testing.T) {
	for name, r := range map[string]int{
		"radiusNone": radiusNone,
		"radiusXS":   radiusXS,
		"radiusSM":   radiusSM,
		"radiusMD":   radiusMD,
		"radiusLG":   radiusLG,
		"radiusXL":   radiusXL,
		"radius2XL":  radius2XL,
	} {
		if r%4 != 0 {
			t.Errorf("%s = %d, want multiple of 4", name, r)
		}
	}
	radii := []int{radiusNone, radiusXS, radiusSM, radiusMD, radiusLG, radiusXL, radius2XL, radiusFull}
	for i := 1; i < len(radii); i++ {
		if radii[i-1] >= radii[i] {
			t.Errorf("radius scale not strictly increasing at %d: %d >= %d", i, radii[i-1], radii[i])
		}
	}
	if popoverRadius-padPopover != controlRadius {
		t.Errorf("concentric popover rule violated: popoverRadius(%d) - padPopover(%d) != controlRadius(%d)",
			popoverRadius, padPopover, controlRadius)
	}
	if !(tileRadius > wellRadius && wellRadius > controlRadius && controlRadius > segInnerRadius) {
		t.Errorf("service nested radius chain violated: tile=%d well=%d control=%d segInner=%d",
			tileRadius, wellRadius, controlRadius, segInnerRadius)
	}
}

func TestElevationZOrderAndDarkShadows(t *testing.T) {
	zs := []int{zLayerBase, zLayerRaised, zLayerPopover, zLayerSheet, zLayerDialog, zLayerDialogNested, zLayerToast, zLayerTooltip}
	for i := 1; i < len(zs); i++ {
		if zs[i-1] >= zs[i] {
			t.Errorf("z-layer order violated at %d: %d >= %d", i, zs[i-1], zs[i])
		}
	}
	pairs := []struct {
		name  string
		light []style.BoxShadow
		dark  []style.BoxShadow
	}{
		{"drawer", shadowDrawerLight, shadowDrawerDark},
		{"popover", shadowPopoverLight, shadowPopoverDark},
		{"sheet", shadowSheetLight, shadowSheetDark},
		{"dialog", shadowDialogLight, shadowDialogDark},
		{"toast", shadowToastLight, shadowToastDark},
	}
	for _, p := range pairs {
		if len(p.light) < 2 || len(p.dark) < 2 {
			t.Errorf("%s: want dual-layer shadows (key + ambient)", p.name)
			continue
		}
		if p.dark[0].Color.A <= p.light[0].Color.A {
			t.Errorf("%s: dark key shadow alpha (%d) should exceed light (%d)", p.name, p.dark[0].Color.A, p.light[0].Color.A)
		}
	}
	prev := themePaletteSig.Peek()
	defer themePaletteSig.Set(prev)

	themePaletteSig.Set(BaselinePalette(false))
	if got := fillOverlay(); got != BaselinePalette(false).SurfaceContainerLowest {
		t.Errorf("light fillOverlay = %v, want SurfaceContainerLowest", got)
	}
	themePaletteSig.Set(BaselinePalette(true))
	if got := fillOverlay(); got != BaselinePalette(true).SurfaceContainerHigh {
		t.Errorf("dark fillOverlay = %v, want SurfaceContainerHigh", got)
	}
}
