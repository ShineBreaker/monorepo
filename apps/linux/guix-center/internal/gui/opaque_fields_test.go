// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/locales"
)

// TestAppSourceKernelCustomVsBuiltin verifies that an upstream kernel symbol
// yields an enum selector while a customized (package …) expression stays
// opaque instead of being forced into an enum autocomplete.
func TestAppSourceKernelCustomVsBuiltin(t *testing.T) {
	loadFields := func(scm string) []Field {
		t.Helper()
		dir := t.TempDir()
		if err := os.WriteFile(filepath.Join(dir, "config.scm"), []byte(scm), 0o644); err != nil {
			t.Fatal(err)
		}
		a := newIsolatedApp(t)
		if err := a.Open(dir); err != nil {
			t.Fatalf("Open: %v", err)
		}
		return NewAppSource(a).Fields("system")
	}

	builtinFields := loadFields(`(use-modules (gnu))
(define %system
  (operating-system
   (host-name "demo")
   (kernel linux-cachyos)))
%system
`)
	var builtinKernel *Field
	for i := range builtinFields {
		if builtinFields[i].Title == "kernel" {
			builtinKernel = &builtinFields[i]
			break
		}
	}
	if builtinKernel == nil {
		t.Fatalf("missing builtin kernel field: %+v", builtinFields)
	}
	if builtinKernel.Opaque || builtinKernel.Kind != "enum" || len(builtinKernel.Options) == 0 {
		t.Errorf("builtin kernel = %+v, want non-opaque enum with options", *builtinKernel)
	}

	customFields := loadFields(`(use-modules (gnu))
(define %system
  (operating-system
   (host-name "demo")
   (kernel (package
             (inherit linux-cachyos)
             (properties '())))))
%system
`)
	var customKernel *Field
	for i := range customFields {
		if customFields[i].Title == "kernel" {
			customKernel = &customFields[i]
			break
		}
	}
	if customKernel == nil {
		t.Fatalf("missing custom kernel field: %+v", customFields)
	}
	if !customKernel.Opaque || customKernel.Kind == "enum" || len(customKernel.Options) != 0 {
		t.Errorf("custom kernel = %+v, want opaque non-enum without options", *customKernel)
	}
}

// TestOpaqueStructuredFieldsRenderLikeAlistNested verifies that customized
// kernel, bootloader, and nested record list (servers) render the calm
// 「嵌套值」chip +「代码片段」action aligned to the control column, with no raw
// multi-line code leaked into the form row or inline code editor.
func TestOpaqueStructuredFieldsRenderLikeAlistNested(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	fields := []Field{
		{
			ID:     "config.scm#define/%system/kernel",
			Title:  "kernel",
			Kind:   "string",
			Opaque: true,
			IsSet:  true,
			Value:  "(package\n  (inherit linux-cachyos)\n  (properties '()))",
		},
		{
			ID:     "config.scm#define/%system/bootloader",
			Title:  "bootloader",
			Kind:   "string",
			Opaque: true,
			IsSet:  true,
			Value:  "(bootloader-configuration\n  (bootloader (bootloader (inherit grub-efi-bootloader))))",
		},
		{
			ID:     "config.scm#mc0/servers",
			Title:  "servers",
			Kind:   "string",
			Opaque: true,
			IsSet:  true,
			Value:  "(list (ntp-server (type 'pool) (address \"cn.pool.ntp.org\")))",
		},
		{
			ID:     "config.scm#mc1/handle-power-key",
			Title:  "handle-power-key",
			Kind:   "string",
			Opaque: false,
			IsSet:  true,
			Value:  "lock",
		},
	}

	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(860)).Children(func() {
			for i, f := range fields {
				field := f
				if fieldUsesCompactControl(field) {
					prefRowCompact(i == len(fields)-1, field.Title, field.Doc, func() {
						sh.fieldEditor(field)
					})
				} else {
					prefRow(i == len(fields)-1, field.Title, field.Doc, func() {
						sh.fieldEditor(field)
					})
				}
			}
		})
	}, 900, 400)
	tt.Frame()

	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleTextField && info.Multiline {
			t.Errorf("opaque compound field leaked inline multiline editor: %+v", info)
		}
	}
	texts := tt.Texts()
	joined := strings.Join(texts, "\n")
	for _, rawLeak := range []string{"(package", "(bootloader-configuration", "(list (ntp-server"} {
		if strings.Contains(joined, rawLeak) {
			t.Errorf("raw Scheme code %q leaked into form row texts: %v", rawLeak, texts)
		}
	}
	nestedCount := 0
	snippetCount := 0
	for _, txt := range texts {
		if txt == locales.AlistValueNested() {
			nestedCount++
		}
		if txt == locales.ActionViewSnippet() {
			snippetCount++
		}
	}
	if nestedCount != 3 || snippetCount != 3 {
		t.Errorf("nested=%d snippet=%d, want 3 each; texts=%v", nestedCount, snippetCount, texts)
	}

	// Verify the「嵌套值」chip aligns with the sibling scalar input's left edge.
	nestedRect, ok := tt.Find(locales.AlistValueNested())
	if !ok {
		t.Fatalf("missing %q badge", locales.AlistValueNested())
	}
	var scalarInput ui.AccessInfo
	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleTextField && info.Value == "lock" {
			scalarInput = info
			break
		}
	}
	if scalarInput.Bounds.W <= 0 {
		t.Fatalf("missing scalar input for handle-power-key")
	}
	if diff := nestedRect.X - scalarInput.Bounds.X; diff < -2 || diff > 16 {
		t.Errorf("nested badge X=%.1f misaligned with scalar input X=%.1f", nestedRect.X, scalarInput.Bounds.X)
	}
}
