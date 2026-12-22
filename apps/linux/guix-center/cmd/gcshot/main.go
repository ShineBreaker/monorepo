// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// gcshot renders the shell's pages offscreen to PNGs, so visual
// verification never needs a visible window or the user's focus.
// Usage:
//
//	gcshot -repo /path/to/configs -page /settings -dark=false -out /tmp/shot.png
package main

import (
	"flag"
	"fmt"
	"image/png"
	"log"
	"os"
	"strings"
	"time"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/gui"
)

func main() {
	repo := flag.String("repo", "", "config repository to open; empty uses the fake source")
	page := flag.String("page", "/deploy", "route to render")
	dark := flag.Bool("dark", false, "render the dark theme")
	expand := flag.String("expand", "", "service row key to pre-expand")
	selectRows := flag.String("select", "", "comma-separated service row keys to pre-check")
	register := flag.Bool("register", false, "open the batch registration dialog")
	classifyNew := flag.Bool("classify-new", false, "pre-select the new-domain classification target")
	doc := flag.String("doc", "", "open the contextual doc drawer on this symbol or topic")
	change := flag.String("change", "", "pre-select the git change of this path")
	expandSem := flag.Bool("expand-sem", false, "pre-expand semantic diff summaries")
	query := flag.String("query", "", "pre-fill catalog search query")
	scrollY := flag.Float64("scroll", 0, "scroll Y offset before capture")
	out := flag.String("out", "/tmp/gcshot.png", "PNG output path")
	w := flag.Int("width", 1280, "window width in DIPs")
	h := flag.Int("height", 860, "window height in DIPs")
	flag.Parse()

	var src gui.Source
	bare := os.Getenv("GCSHOT_BARE") != ""
	if bare {
		src = gui.NewBare()
	} else if *repo != "" {
		a := app.New()
		if err := a.Open(*repo); err != nil {
			log.Printf("open: %v", err)
		}
		a.WaitIdle()
		src = gui.NewAppSource(a)
	} else {
		src = gui.NewFake()
	}
	shell := gui.New(src)
	themes := gui.NewThemeManager("/nonexistent-theme.json", func() bool { return *dark }, "system")
	themes.SyncSignals()
	shell.AttachThemes(themes)
	shell.Navigate(*page)
	if *expand != "" {
		shell.ExpandService(*expand)
	}
	if *selectRows != "" {
		shell.SelectRows(strings.Split(*selectRows, ",")...)
	}
	if *classifyNew {
		shell.PickClassifyNewDomain()
	}
	if *register {
		shell.OpenRegisterDialog()
	}
	if *doc != "" {
		shell.OpenDocDrawer(*doc)
	}
	if *expandSem {
		shell.PreExpandSem()
	}
	if *change != "" {
		shell.SelectGitChange(*change)
	}
	if *query != "" {
		if strings.Contains(*page, "services") {
			shell.SetCatalogQuery("services", *query)
		} else {
			shell.SetCatalogQuery("packages", *query)
		}
	}
	tt := ui.NewTester(func() {
		ui.Themed(gui.ThemeSignal()).Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			shell.View()
		})
	}, float32(*w), float32(*h))
	tt.Frame()
	if *scrollY > 0 {
		tt.Scroll(ui.Point{X: float32(*w) * 0.6, Y: float32(*h) * 0.7}, 0, float32(*scrollY))
		tt.Frame()
		for i := 0; i < 60 && tt.Animating(); i++ {
			tt.Advance(16 * time.Millisecond)
		}
	}
	img := tt.Image()
	f, err := os.Create(*out)
	if err != nil {
		log.Fatal(err)
	}
	defer f.Close()
	if err := png.Encode(f, img); err != nil {
		log.Fatal(err)
	}
	fmt.Println(out)
}
