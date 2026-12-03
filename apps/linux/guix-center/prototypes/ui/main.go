// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// 原型 A：验证原生界面的四件事：中文输入法（fcitx5）在输入框可用、CJK 字体回退、
// 两代 configuration.scm 的并排 diff 可读、自定义 Scheme 高亮的编辑器可用。
//
//	go run ./prototypes/ui
//
// 不属于正式包，结论记入 docs/DECISIONS.md。
package main

import (
	"fmt"
	"log"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"time"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
)

type gen struct {
	Number int
	Time   string
	Config string
}

type proto struct {
	page       string
	typed      string
	area       string
	switched   bool
	selA, selB string
	diffs      *editor.DiffState
	code       *editor.State
	gens       []gen
	genList    ui.ListState
	pickA      int
	pickB      int
	openMs     int64
	imeNote    string
}

func main() {
	t0 := time.Now()
	app := &proto{}
	if err := app.load(); err != nil {
		log.Print("load: ", err)
	}
	app.openMs = time.Since(t0).Milliseconds()
	mygo.App.WhenReady(func() {
		mygo.NewWindow(mygo.WindowOptions{
			Title: "Guix Center · 原型 A", Width: 1280, Height: 820, MinWidth: 900, MinHeight: 600,
			BackgroundColor: "light-dark(#f6f7f9, #0f1115)", Content: ui.View(app.view),
		})
	})
	if err := mygo.App.Run(); err != nil {
		log.Fatal(err)
	}
}

var reGen = regexp.MustCompile("(?m)^(?:第 )?([0-9]+)(?: 代)?[\t ]+(.+)$")
var reCfg = regexp.MustCompile(`(?:配置文件|Config file):\s*(\S+)`)

func (app *proto) load() error {
	// 两代配置：从 guix system list-generations 取配置文件路径。
	out, _ := exec.Command("guix", "system", "list-generations").Output()
	text := string(out)
	cfgs := reCfg.FindAllStringSubmatch(text, -1)
	for i, m := range reGen.FindAllStringSubmatch(text, -1) {
		var number int
		fmt.Sscanf(m[1], "%d", &number)
		g := gen{Number: number, Time: strings.TrimSpace(m[2])}
		if i < len(cfgs) {
			g.Config = cfgs[i][1]
		}
		app.gens = append(app.gens, g)
	}
	if len(app.gens) >= 2 {
		app.pickA, app.pickB = len(app.gens)-2, len(app.gens)-1
	} else if len(app.gens) == 0 {
		app.gens = []gen{{Number: 0, Time: "无", Config: "/run/current-system/configuration.scm"}, {Number: 1, Time: "无", Config: "/run/current-system/configuration.scm"}}
	}
	a, b := app.gens[app.pickA].Config, app.gens[app.pickB].Config
	oldText, _ := os.ReadFile(a)
	newText, _ := os.ReadFile(b)
	if oldText == nil {
		oldText = []byte("(missing " + a + ")")
	}
	if newText == nil {
		newText = []byte("(missing " + b + ")")
	}
	lang := schemeLanguage()
	before, after := editor.NewBuffer(string(oldText)), editor.NewBuffer(string(newText))
	before.SetLanguage(lang)
	after.SetLanguage(lang)
	app.diffs = &editor.DiffState{Old: before, New: after}

	src, _ := os.ReadFile(filepath.Join("/run/current-system", "configuration.scm"))
	buf := editor.NewBuffer(string(src))
	buf.SetLanguage(lang)
	app.code = &editor.State{Buffer: buf}
	return nil
}

func (app *proto) view(c *ui.Context) {
	ui.Row(c).Fill().AlignItems(ui.Stretch).Children(func() {
		app.side(c)
		ui.Column(c).Fill().Padding(20).Gap(14).Children(func() {
			ui.Text(c, fmt.Sprintf("打开耗时 %d ms · 共 %d 代 · 对比第 %d 代与第 %d 代",
				app.openMs, len(app.gens), app.gens[app.pickA].Number, app.gens[app.pickB].Number)).
				TextColor(c.Theme().TextMuted)
			switch app.page {
			case "ime":
				app.ime(c)
			case "diff":
				app.diff(c)
			case "code":
				editor.View(c, app.code).Grow(1).FillWidth()
			case "table":
				app.table(c)
			}
		})
	})
}

func (app *proto) side(c *ui.Context) {
	ui.Sidebar(c, &app.page, func() {
		ui.SidebarItem(c, "ime", nil, "输入法测试")
		ui.SidebarItem(c, "diff", nil, "两代对比")
		ui.SidebarItem(c, "code", nil, "Scheme 编辑器")
		ui.SidebarItem(c, "table", nil, "世代表格")
	}).Width(200)
}

func (app *proto) ime(c *ui.Context) {
	ui.Column(c).Gap(14).Children(func() {
		ui.Text(c, "中文输入法测试").FontSize(20).Bold()
		ui.Text(c, "在下面两个输入框里用 fcitx5 打中文，看预编辑、候选窗位置、上屏是否正常。").TextColor(c.Theme().TextMuted)
		ui.Form(c, func() {
			ui.Field(c, "单行", func() { ui.TextInput(c, &app.typed) })
			ui.Field(c, "多行", func() { ui.TextArea(c, &app.area) })
			ui.Field(c, "开关", func() { ui.Switch(c, &app.switched) })
		})
		ui.Fieldset(c, "回显", func() {
			ui.Column(c).Padding(12).Gap(6).Children(func() {
				ui.Text(c, app.typed).FontSize(16)
				ui.Text(c, app.area)
			})
		}).FillWidth()
		ui.Text(c, "字体回退检查：简体中文 繁體字 日本語 한국어 ༼ つ ◕_◕ ༽つ — 「引号」· 省略号……").FontSize(16)
	})
}

func (app *proto) diff(c *ui.Context) {
	ui.Column(c).Gap(10).Children(func() {
		labels := app.genLabels()
		if app.selA == "" && len(labels) > 0 {
			app.selA, app.selB = labels[app.pickA], labels[app.pickB]
		}
		ui.Row(c).AlignItems(ui.Center).Gap(12).Children(func() {
			ui.Text(c, "旧一代").TextColor(c.Theme().TextMuted)
			if ui.Select(c, &app.selA, labels).Changed() {
				app.pickA = indexOf(labels, app.selA)
				app.reloadDiff()
			}
			ui.Text(c, "新一代").TextColor(c.Theme().TextMuted)
			if ui.Select(c, &app.selB, labels).Changed() {
				app.pickB = indexOf(labels, app.selB)
				app.reloadDiff()
			}
			split := app.diffs.Layout == editor.DiffSplit
			if ui.Switch(c, &split).Changed() {
				if split {
					app.diffs.Layout = editor.DiffSplit
				} else {
					app.diffs.Layout = editor.DiffUnified
				}
			}
			ui.Text(c, "并排").TextColor(c.Theme().TextMuted)
		})
		editor.DiffView(c, app.diffs).Grow(1).FillWidth()
	})
}

func (app *proto) reloadDiff() {
	a, _ := os.ReadFile(app.gens[app.pickA].Config)
	b, _ := os.ReadFile(app.gens[app.pickB].Config)
	lang := schemeLanguage()
	ob, nb := editor.NewBuffer(string(a)), editor.NewBuffer(string(b))
	ob.SetLanguage(lang)
	nb.SetLanguage(lang)
	app.diffs.Old, app.diffs.New = ob, nb
}

func (app *proto) genLabels() []string {
	labels := make([]string, len(app.gens))
	for i, g := range app.gens {
		labels[i] = fmt.Sprintf("第 %d 代 · %s", g.Number, g.Time)
	}
	return labels
}

func (app *proto) table(c *ui.Context) {
	ui.Text(c, "世代列表（ui.Table）").FontSize(20).Bold()
	cols := []ui.TableColumn{{Title: "代号", Width: 80}, {Title: "时间", Width: 320}, {Title: "配置文件"}}
	app.genList.Selected = &app.pickB
	ui.Table(c, &app.genList, cols, len(app.gens), func(row, col int) {
		g := app.gens[row]
		switch col {
		case 0:
			ui.Text(c, fmt.Sprint(g.Number))
		case 1:
			ui.Text(c, g.Time)
		case 2:
			ui.Text(c, g.Config)
		}
	}).Grow(1).FillWidth()
}

// ---- Scheme 高亮 ----

func schemeLanguage() *editor.Language {
	return &editor.Language{
		Name: "Scheme", Extensions: []string{".scm", ".ss"},
		LineComment: ";", BlockComment: [2]string{"#|", "|#"},
		Brackets:  []editor.BracketPair{{Open: "(", Close: ")"}, {Open: "[", Close: "]"}, {Open: "{", Close: "}"}},
		AutoClose: []editor.BracketPair{{Open: "(", Close: ")"}, {Open: "[", Close: "]"}, {Open: "\"", Close: "\""}},
		WordChars: "-?!*<>=/+.:", TabSize: 2,
		Tokenizer: editor.TokenizerFunc(tokenizeScheme),
	}
}

var schemeKeywords = map[string]bool{}

func init() {
	for _, w := range strings.Fields(`define define* define-public define-module define-syntax define-record-type lambda λ let let* letrec letrec* let-values let*-values if when unless cond case else => and or not begin do while quote quasiquote unquote unquote-splicing use-modules use-package add-to-load-path set! values call/cc call-with-current-continuation dynamic-wind with-exception-handler catch throw error match match-lambda let-keywords define*` + " services packages operating-system home-environment manifest specifications->packages specifications->manifest file-system mapped-device user-account user-group bootloader-configuration shepherd-service simple-service service list append cons cons* car cdr map for-each fold filter remove sort apply string-append lambda* gexp -> local-file program-file plain-file mixed-text-file file-append)") {
		schemeKeywords[w] = true
	}
}

func tokenizeScheme(line string, state uint64, tokens []editor.Token) ([]editor.Token, uint64) {
	toks := tokens[:0]
	emit := func(end int, kind editor.TokenKind) {
		if n := len(toks); n > 0 && toks[n-1].Kind == kind && kind == editor.TokenText && toks[n-1].End == end {
			return
		}
		toks = append(toks, editor.Token{End: end, Kind: kind})
	}
	i := 0
	if state == 1 { // 续接字符串
		j := 0
		for j < len(line) {
			if line[j] == '\\' {
				j += 2
				continue
			}
			if line[j] == '"' {
				j++
				break
			}
			j++
		}
		if j > len(line) {
			j = len(line)
		}
		emit(j, editor.TokenString)
		i = j
		if !(j > 0 && line[j-1] == '"') {
			return toks, 1
		}
		state = 0
	} else if state == 2 { // 续接块注释
		j := strings.Index(line, "|#")
		if j < 0 {
			emit(len(line), editor.TokenComment)
			return toks, 2
		}
		emit(j+2, editor.TokenComment)
		i = j + 2
		state = 0
	}
	for i < len(line) {
		rest := line[i:]
		c := line[i]
		switch {
		case c == ';':
			emit(len(line), editor.TokenComment)
			i = len(line)
		case strings.HasPrefix(rest, "#|"):
			j := strings.Index(rest[2:], "|#")
			if j < 0 {
				emit(len(line), editor.TokenComment)
				return toks, 2
			}
			emit(i+2+j+2, editor.TokenComment)
			i += 2 + j + 2
		case c == '"':
			j := i + 1
			for j < len(line) {
				if line[j] == '\\' {
					j += 2
					continue
				}
				if line[j] == '"' {
					j++
					break
				}
				j++
			}
			if j > len(line) {
				j = len(line)
			}
			emit(j, editor.TokenString)
			i = j
			if !(j > i-1 && j > 0 && line[j-1] == '"') {
				return toks, 1
			}
		case c == ' ' || c == '\t':
			j := i
			for j < len(line) && (line[j] == ' ' || line[j] == '\t') {
				j++
			}
			emit(j, editor.TokenText)
			i = j
		case c == '(' || c == ')' || c == '[' || c == ']' || c == '{' || c == '}' || c == '\'' || c == '`':
			emit(i+1, editor.TokenPunctuation)
			i++
		case strings.HasPrefix(rest, "#t") || strings.HasPrefix(rest, "#f") || strings.HasPrefix(rest, "#true") || strings.HasPrefix(rest, "#false"):
			j := i + 2
			for j < len(line) && !isSpace(line[j]) && line[j] != '(' && line[j] != ')' {
				j++
			}
			emit(j, editor.TokenConstant)
			i = j
		case strings.HasPrefix(rest, "#\\"):
			j := i + 2
			for j < len(line) && !isSpace(line[j]) && line[j] != '(' && line[j] != ')' {
				j++
			}
			emit(j, editor.TokenConstant)
			i = j
		case strings.HasPrefix(rest, "#:") || strings.HasPrefix(rest, "#~") || strings.HasPrefix(rest, "#$"):
			j := i
			for j < len(line) && !isSpace(line[j]) && line[j] != '(' && line[j] != ')' {
				j++
			}
			emit(j, editor.TokenProperty)
			i = j
		case c >= '0' && c <= '9' || (c == '-' || c == '+' || c == '.') && i+1 < len(line) && line[i+1] >= '0' && line[i+1] <= '9' || c == '#' && i+1 < len(line) && strings.ContainsRune("xbodei", rune(line[i+1])):
			j := i + 1
			for j < len(line) && !isSpace(line[j]) && line[j] != '(' && line[j] != ')' {
				j++
			}
			emit(j, editor.TokenNumber)
			i = j
		case c == '%' || c == '$':
			j := i + 1
			for j < len(line) && isWordByte(line[j]) {
				j++
			}
			emit(j, editor.TokenVariable)
			i = j
		case isAlpha(c):
			j := i + 1
			for j < len(line) && isWordByte(line[j]) {
				j++
			}
			word := line[i:j]
			kind := editor.TokenText
			if schemeKeywords[word] {
				kind = editor.TokenKeyword
			} else if strings.HasSuffix(word, "?") || strings.HasPrefix(word, "make-") || strings.HasPrefix(word, "%") {
				kind = editor.TokenFunction
			} else if k := j; k < len(line) && line[k] == '(' {
				kind = editor.TokenFunction
			}
			emit(j, kind)
			i = j
		default:
			j := i + 1
			for j < len(line) && !isSpace(line[j]) && strings.IndexByte("()[]{}\"';", line[j]) < 0 {
				j++
			}
			emit(j, editor.TokenText)
			i = j
		}
	}
	return toks, state
}

func indexOf(xs []string, x string) int {
	for i, v := range xs {
		if v == x {
			return i
		}
	}
	return 0
}

func isSpace(b byte) bool { return b == ' ' || b == '\t' }
func isAlpha(b byte) bool { return b >= 'a' && b <= 'z' || b >= 'A' && b <= 'Z' }
func isWordByte(b byte) bool {
	return isAlpha(b) || b >= '0' && b <= '9' || strings.IndexByte("-?!*<>=/+.:", b) >= 0
}
