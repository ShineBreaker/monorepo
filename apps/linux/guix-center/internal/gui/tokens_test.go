// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"go/ast"
	"go/parser"
	"go/token"
	"path/filepath"
	"strconv"
	"strings"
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
	if fontCaption < 12 {
		t.Errorf("fontCaption = %d, minimum allowed is 12", fontCaption)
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
	zs := []int{zLayerBase, zLayerRaised, zLayerPopover, zLayerSheet, zLayerDialog, zLayerToast, zLayerTooltip}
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
		{"searchFloat", shadowSearchFloatLight, shadowSearchFloatDark},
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

func isRawNumericArg(expr ast.Expr) bool {
	switch e := expr.(type) {
	case *ast.BasicLit:
		return e.Kind == token.INT || e.Kind == token.FLOAT
	case *ast.UnaryExpr:
		lit, ok := e.X.(*ast.BasicLit)
		return ok && (lit.Kind == token.INT || lit.Kind == token.FLOAT)
	default:
		return false
	}
}

func TestGUITokenDiscipline(t *testing.T) {
	files, err := filepath.Glob("*.go")
	if err != nil || len(files) == 0 {
		t.Fatalf("GUI sources: %v", err)
	}
	skip := map[string]bool{
		"tokens.go":      true,
		"theme.go":       true,
		"motion.go":      true,
		"kit_aliases.go": true, // 共享 UI 组件库的机械别名表，不是视图代码
	}
	numericFuncs := map[string]bool{
		"Gap": true, "GapX": true, "GapY": true,
		"Padding": true, "PaddingX": true, "PaddingY": true,
		"PaddingTop": true, "PaddingRight": true, "PaddingBottom": true,
		"PaddingLeft": true, "PaddingStart": true, "PaddingEnd": true,
		"Margin": true, "Radius": true, "FontSize": true, "ZIndex": true,
	}
	rawColorFuncs := map[string]bool{
		"Hex": true, "RGBA": true, "RGB": true,
	}
	rawSurfaceIdents := map[string]bool{
		"palSurfaceContainer":        true,
		"palSurfaceContainerLow":     true,
		"palSurfaceContainerLowest":  true,
		"palSurfaceContainerHigh":    true,
		"palSurfaceContainerHighest": true,
	}

	fs := token.NewFileSet()
	for _, file := range files {
		if strings.HasSuffix(file, "_test.go") || skip[filepath.Base(file)] {
			continue
		}
		f, err := parser.ParseFile(fs, file, nil, 0)
		if err != nil {
			t.Fatal(err)
		}
		stylePkg := ""
		for _, imp := range f.Imports {
			pkg, _ := strconv.Unquote(imp.Path.Value)
			if pkg != "github.com/egoist/mygo/style" {
				continue
			}
			stylePkg = "style"
			if imp.Name != nil {
				stylePkg = imp.Name.Name
			}
		}

		ast.Inspect(f, func(n ast.Node) bool {
			switch node := n.(type) {
			case *ast.CallExpr:
				sel, ok := node.Fun.(*ast.SelectorExpr)
				if !ok || stylePkg == "" {
					return true
				}
				id, ok := sel.X.(*ast.Ident)
				if !ok {
					return true
				}
				if sel.Sel.Name == "AlertDialog" && id.Name == "ui" {
					t.Errorf("%s: raw ui.AlertDialog is forbidden; use confirmDialog", fs.Position(sel.Pos()))
				}
				if id.Name != stylePkg {
					return true
				}
				if rawColorFuncs[sel.Sel.Name] {
					t.Errorf("%s: raw color call style.%s is forbidden outside theme.go/tokens.go", fs.Position(sel.Pos()), sel.Sel.Name)
				}
				if numericFuncs[sel.Sel.Name] {
					for _, arg := range node.Args {
						if isRawNumericArg(arg) {
							t.Errorf("%s: raw numeric literal in style.%s; use design token", fs.Position(arg.Pos()), sel.Sel.Name)
						}
					}
				}
				if sel.Sel.Name == "FontSize" && filepath.Base(file) != "textview.go" {
					t.Errorf("%s: raw style.FontSize is forbidden outside tokens.go/textview.go; use textStyle*()", fs.Position(sel.Pos()))
				}
				if sel.Sel.Name == "BorderWidth" {
					for _, arg := range node.Args {
						if isRawNumericArg(arg) {
							t.Errorf("%s: raw numeric literal in style.BorderWidth; use borderNone/borderThin", fs.Position(arg.Pos()))
						}
					}
				}
			case *ast.CompositeLit:
				sel, ok := node.Type.(*ast.SelectorExpr)
				if !ok || stylePkg == "" {
					return true
				}
				id, ok := sel.X.(*ast.Ident)
				if ok && id.Name == stylePkg && sel.Sel.Name == "BoxShadow" {
					t.Errorf("%s: raw style.BoxShadow literal is forbidden outside tokens.go", fs.Position(sel.Pos()))
				}
			case *ast.SelectorExpr:
				id, ok := node.X.(*ast.Ident)
				if ok && stylePkg != "" && id.Name == stylePkg && node.Sel.Name == "Palette" {
					t.Errorf("%s: direct style.Palette access is forbidden outside theme.go", fs.Position(node.Pos()))
				}
			case *ast.Ident:
				if rawSurfaceIdents[node.Name] {
					t.Errorf("%s: raw surface helper %s is forbidden; use semantic fill* token", fs.Position(node.Pos()), node.Name)
				}
			}
			return true
		})
	}
}
