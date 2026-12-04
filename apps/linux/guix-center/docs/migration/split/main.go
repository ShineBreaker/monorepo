// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Command split turns the tangled single-file Guix config into the pure-Scheme
// module layout of docs/migration/plan.md, moving every define by byte range
// (no re-serialization) and rebasing only the relative paths that resolve
// against the containing file's directory.
//
// Input is tmp/w16-base-entry.scm in the config repo: the stage-1 entry, which
// is the original tangle with every relative path already rewritten relative
// to the repo root. Both the input and the output live in the config repo;
// this program only writes there.
//
// Usage: go run ./docs/migration/split
package main

import (
	"fmt"
	"os"
	"path"
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

const (
	repo     = "/home/brokenshine/Projects/dotfiles/guix/Guix-configs"
	basePath = repo + "/tmp/w16-base-entry.scm"
	machines = repo + "/tmp/w16-base-machines.scm"
)

type fileSpec struct {
	path string
	defs []string
}

var src []byte
var root *sexp.Node
var importsAll string

func text(n *sexp.Node) string        { return string(src[n.Start:n.End]) }
func forms(n *sexp.Node) []*sexp.Node { return n.Forms() }

func top(name string) *sexp.Node {
	d := root.Define(name)
	if d == nil {
		panic("missing top-level define " + name)
	}
	return d
}

// fields returns field name to value node for %system / %home.
func fields(def string) map[string]*sexp.Node {
	d := top(def)
	fs := forms(d)
	if len(fs) < 3 || fs[2].Kind != sexp.List {
		panic("unexpected shape of " + def)
	}
	m := make(map[string]*sexp.Node)
	for _, f := range forms(fs[2])[1:] {
		key := forms(f)[0].Text
		m[key] = forms(f)[1]
	}
	return m
}

// rebase rewrites the known relative path literals of a define body so that
// they resolve to the same files from dstDir (repo-relative) as they did from
// the repo root in the stage-1 entry.
func rebase(body, dstDir string) string {
	for _, target := range pathTargets {
		trailing := strings.HasSuffix(target, "/")
		clean := strings.TrimSuffix(target, "/")
		rel, err := relPath(dstDir, clean)
		if err != nil {
			panic(err)
		}
		if trailing {
			rel += "/"
		}
		old := `"` + target + `"`
		if !strings.Contains(body, old) {
			continue
		}
		body = strings.ReplaceAll(body, old, `"`+rel+`"`)
	}
	return body
}

func relPath(fromDir, target string) (string, error) {
	from := strings.Split(fromDir, "/")
	to := strings.Split(target, "/")
	i := 0
	for i < len(from) && i < len(to) && from[i] == to[i] {
		i++
	}
	var parts []string
	for j := i; j < len(from); j++ {
		parts = append(parts, "..")
	}
	parts = append(parts, to[i:]...)
	return path.Join(parts...), nil
}

// pathTargets is every relative path literal that resolves against the source
// file's directory, as written in the stage-1 entry (repo-root relative).
var pathTargets = []string{
	"tmp/clipsync.scm",
	"tmp/logind-lock-bridge.scm",
	"tmp/smartd.conf",
	"tmp/nm-dispatcher-trusted-connection",
	"tmp/nftables-reconcile",
	"tmp/mihomo-run",
	"tmp/nftables.conf",
	"tmp/v4l2loopback.conf",
	"tmp/mount_options.conf",
	"tmp/50-hibernate.rules",
	"tmp/kanata-laptop.kbd",
	"source/files/flatpak/apps.list",
	"dotfiles/immutable/utilities/.local/bin/winapps-watchdog",
	"dotfiles/mutable/tools/adhoc-services/.local/bin/adhoc-services",
	"dotfiles/mutable/tools/secrets/.local/share/secrets-encrypted/",
	"dotfiles/immutable",
}

func defBody(name, value string) string {
	return "(define " + name + "\n  " + value + ")\n"
}

func procBody(name, args, value string) string {
	return "(define (" + name + " " + args + ")\n  " + value + ")\n"
}

func listOf(items ...string) string {
	return "(list " + strings.Join(items, "\n        ") + ")"
}
func appendOf(items ...string) string {
	return "(append " + strings.Join(items, "\n        ") + ")"
}

func main() {
	var err error
	src, err = os.ReadFile(basePath)
	if err != nil {
		panic(err)
	}
	s, err := sexp.Parse(src)
	if err != nil {
		panic(err)
	}
	root = s.Root
	importsAll = importBlock()

	sys := fields("%system")
	home := fields("%home")

	sysChunks := forms(sys["services"])[1:]
	homeChunks := forms(home["services"])[1:]
	homePkgs := forms(home["packages"])[1:]

	if len(sysChunks) != 20 {
		panic(fmt.Sprintf("system services chunks = %d, want 20", len(sysChunks)))
	}
	if len(homeChunks) != 17 {
		panic(fmt.Sprintf("home services chunks = %d, want 17", len(homeChunks)))
	}
	if len(homePkgs) != 5 {
		panic(fmt.Sprintf("home package chunks = %d, want 5", len(homePkgs)))
	}

	netItems := forms(sysChunks[9])[1:]
	if len(netItems) != 8 {
		panic(fmt.Sprintf("networking chunk items = %d, want 8", len(netItems)))
	}
	virtAppend := forms(sysChunks[18])
	if virtAppend[0].Text != "append" || len(virtAppend) != 3 {
		panic("system chunk 19 is not (append modify-services list)")
	}
	modify := virtAppend[1]
	tailItems := forms(virtAppend[2])[1:]
	if len(tailItems) != 17 {
		panic(fmt.Sprintf("desktop tail items = %d, want 17", len(tailItems)))
	}
	dotItems := forms(homeChunks[12])[1:]
	if len(dotItems) != 2 {
		panic(fmt.Sprintf("dotfiles chunk items = %d, want 2", len(dotItems)))
	}
	envItems := forms(homeChunks[14])[1:]
	if len(envItems) != 2 {
		panic(fmt.Sprintf("environment chunk items = %d, want 2", len(envItems)))
	}

	guixCfg := findHead(modify, "guix-service-type")
	if guixCfg == nil {
		panic("guix-service-type clause not found")
	}
	clause := forms(guixCfg)
	if len(clause) != 4 || clause[3].Head() != "guix-configuration" {
		panic("guix-service-type clause shape unexpected")
	}
	guixCfgNode := clause[3]
	modifyText := text(modify)
	lo := guixCfg.Start - modify.Start
	hi := guixCfg.End - modify.Start
	modifyText = modifyText[:lo] +
		"(guix-service-type config => (%system-guix-configuration config))" +
		modifyText[hi:]

	paths := []string{
		"modules/system/file-systems.scm",
		"modules/lib/helpers.scm",
		"modules/packages/custom.scm",
		"modules/system/base.scm",
		"modules/packages/system.scm",
		"modules/system/kernel.scm",
		"modules/system/boot.scm",
		"modules/system/users.scm",
		"modules/system/substitutes.scm",
		"modules/system/networking.scm",
		"modules/system/virtualization.scm",
		"modules/system/hardware.scm",
		"modules/system/base-services.scm",
		"modules/system/fs-services.scm",
		"modules/system/desktop-services.scm",
		"modules/packages/home-desktop.scm",
		"modules/packages/home-terminal.scm",
		"modules/packages/home-devtools.scm",
		"modules/packages/home-user.scm",
		"modules/home/default-apps.scm",
		"modules/home/desktop-services.scm",
		"modules/home/services.scm",
		"modules/home/environment.scm",
		"modules/home/fonts.scm",
		"modules/home/dotfiles.scm",
	}
	byPath := make(map[string]*fileSpec)
	var files []*fileSpec
	for _, p := range paths {
		f := &fileSpec{path: p}
		byPath[p] = f
		files = append(files, f)
	}
	add := func(file, body string) {
		fs := byPath[file]
		if fs == nil {
			panic("unknown file " + file)
		}
		body = rebase(body, path.Dir(file))
		if file == "modules/system/hardware.scm" {
			// tuned-dir 在档案里按 tmp/ 相对书写（旧 tangle 也用它）；本文件位于
			// modules/system/，比 tmp/ 深一级，故前缀由 tmp/ 换成 ../。
			body = strings.ReplaceAll(body,
				`(string-append "tmp/" (machine-required 'tuned-dir)`,
				`(string-append "../" (machine-required 'tuned-dir)`)
		}
		fs.defs = append(fs.defs, body)
	}

	for _, name := range []string{
		"%mapped-devices-config", "%tmpfs", "%persist-filesystem",
		"%data-filesystem", "%bind-mounts", "%efi-filesystem",
		"%v1-freezer-filesystem", "%file-systems-config", "%swap-devices",
	} {
		add("modules/system/file-systems.scm", text(top(name)))
	}
	for _, name := range []string{
		"home-daemon-service", "root-daemon-service", "root-one-shot-service",
	} {
		add("modules/lib/helpers.scm", text(top(name)))
	}
	for _, name := range []string{"blue-fix", "steam-fixed"} {
		add("modules/packages/custom.scm", text(top(name)))
	}

	fv := func(field string) string { return text(sys[field]) }

	add("modules/system/base.scm", defBody("%timezone", fv("timezone")))
	add("modules/system/base.scm", defBody("%host-name", fv("host-name")))
	add("modules/system/base.scm", defBody("%locale", fv("locale")))
	add("modules/system/base.scm", defBody("%name-service-switch", fv("name-service-switch")))
	add("modules/system/kernel.scm", defBody("%system-initrd", fv("initrd")))
	add("modules/system/kernel.scm", defBody("%system-firmware", fv("firmware")))
	add("modules/system/kernel.scm", defBody("%system-kernel", fv("kernel")))
	add("modules/system/kernel.scm", defBody("%system-kernel-arguments", fv("kernel-arguments")))
	add("modules/system/kernel.scm", defBody("%system-kernel-loadable-modules", fv("kernel-loadable-modules")))
	add("modules/system/users.scm", defBody("%system-users", fv("users")))
	add("modules/system/boot.scm", defBody("%system-bootloader", fv("bootloader")))
	add("modules/packages/system.scm", defBody("%system-packages", fv("packages")))

	oneChunk := []struct {
		idx  int
		name string
		file string
	}{
		{0, "%system-console-services", "modules/system/base-services.scm"},
		{1, "%system-base-daemons", "modules/system/base-services.scm"},
		{2, "%system-nix-ld-service", "modules/system/base-services.scm"},
		{3, "%system-substitute-services", "modules/system/substitutes.scm"},
		{4, "%system-udev-services", "modules/system/hardware.scm"},
		{5, "%system-tuned-service", "modules/system/hardware.scm"},
		{6, "%system-ppd-switch-service", "modules/system/hardware.scm"},
		{7, "%system-usb-autosuspend-udev", "modules/system/hardware.scm"},
		{8, "%system-networking-services", "modules/system/networking.scm"},
		{10, "%system-kernel-modules-services", "modules/system/hardware.scm"},
		{11, "%system-sysctl-services", "modules/system/kernel.scm"},
		{12, "%system-pam-limits", "modules/system/users.scm"},
		{13, "%system-machine-id-service", "modules/system/base-services.scm"},
		{14, "%system-fs-services", "modules/system/fs-services.scm"},
		{15, "%system-xdg-dirs-service", "modules/system/base-services.scm"},
		{16, "%system-trash-utab-service", "modules/system/fs-services.scm"},
		{17, "%system-kanata-service", "modules/system/hardware.scm"},
	}
	for _, c := range oneChunk {
		add(c.file, defBody(c.name, text(sysChunks[c.idx])))
	}

	add("modules/system/networking.scm", defBody("%system-dnsmasq-service", listOf(text(netItems[0]))))
	add("modules/system/virtualization.scm",
		defBody("%system-virtualization-services", listOf(text(netItems[1]), text(netItems[2]))))
	add("modules/system/networking.scm", defBody("%system-static-networking", listOf(text(netItems[3]))))
	add("modules/system/virtualization.scm", defBody("%system-virtlog-service", listOf(text(netItems[4]))))
	add("modules/system/virtualization.scm",
		defBody("%system-waydroid-services", listOf(text(netItems[5]), text(netItems[6]), text(netItems[7]))))

	add("modules/system/substitutes.scm",
		procBody("%system-guix-configuration", "config", text(guixCfgNode)))

	add("modules/system/desktop-services.scm",
		defBody("%system-desktop-modifications", modifyText))
	tailNames := []struct {
		name string
		file string
	}{
		{"%system-block-qq-hosts", "modules/system/desktop-services.scm"},
		{"%system-bluetooth-service", "modules/system/hardware.scm"},
		{"%system-earlyoom-service", "modules/system/hardware.scm"},
		{"%system-fingerprint-pam", "modules/system/desktop-services.scm"},
		{"%system-fingerprint-udev", "modules/system/hardware.scm"},
		{"%system-fprintd-service", "modules/system/hardware.scm"},
		{"%system-gamemode-service", "modules/system/desktop-services.scm"},
		{"%system-gvfs-service", "modules/system/desktop-services.scm"},
		{"%system-oo7-pam", "modules/system/users.scm"},
		{"%system-greetd-service", "modules/system/desktop-services.scm"},
		{"%system-hibernate-polkit", "modules/system/desktop-services.scm"},
		{"%system-mysql-service", "modules/system/base-services.scm"},
		{"%system-opentabletdriver-service", "modules/system/hardware.scm"},
		{"%system-rtkit-service", "modules/system/hardware.scm"},
		{"%system-sunshine-service", "modules/system/desktop-services.scm"},
		{"%system-thermald-service", "modules/system/hardware.scm"},
		{"%system-udisks-service", "modules/system/fs-services.scm"},
	}
	for i, t := range tailNames {
		add(t.file, defBody(t.name, listOf(text(tailItems[i]))))
	}

	homePkgNames := []string{
		"%home-desktop-packages",
		"%home-terminal-packages",
		"%home-devtools-packages",
		"%home-user-packages",
	}
	homePkgFiles := []string{
		"modules/packages/home-desktop.scm",
		"modules/packages/home-terminal.scm",
		"modules/packages/home-devtools.scm",
		"modules/packages/home-user.scm",
	}
	for i, name := range homePkgNames {
		add(homePkgFiles[i], defBody(name, text(homePkgs[i])))
	}
	add("modules/packages/custom.scm", defBody("%home-custom-packages", text(homePkgs[4])))

	add("modules/home/default-apps.scm", defBody("%home-default-apps-services", text(homeChunks[0])))
	add("modules/home/desktop-services.scm", defBody("%home-desktop-services", text(homeChunks[1])))
	add("modules/home/desktop-services.scm", defBody("%home-essential-services", text(homeChunks[2])))
	var tools []string
	for i := 3; i <= 9; i++ {
		tools = append(tools, text(homeChunks[i]))
	}
	add("modules/home/services.scm", defBody("%home-tool-services", appendOf(tools...)))
	add("modules/home/services.scm", defBody("%home-neomacs-service", text(homeChunks[10])))
	add("modules/home/services.scm", defBody("%home-telemetry-service", listOf(text(envItems[1]))))
	add("modules/home/dotfiles.scm", defBody("%home-dotfiles-services", text(homeChunks[11])))
	add("modules/home/dotfiles.scm", defBody("%home-dotfiles-links", listOf(text(dotItems[0]))))
	add("modules/home/environment.scm",
		defBody("%home-file-extras", appendOf(listOf(text(dotItems[1])), text(homeChunks[13]))))
	add("modules/home/environment.scm",
		defBody("%home-environment-variables", listOf(text(envItems[0]))))
	add("modules/home/fonts.scm", defBody("%home-font-services", text(homeChunks[15])))

	for _, f := range files {
		var b strings.Builder
		b.WriteString(header(f.path))
		b.WriteString(importsAll)
		b.WriteString("\n\n")
		for i, d := range f.defs {
			if i > 0 {
				b.WriteString("\n")
			}
			b.WriteString(d)
		}
		writeFile(f.path, b.String())
	}

	homeBody := "(define %home\n  (home-environment\n   (packages\n    (append %home-desktop-packages\n" +
		"            %home-terminal-packages\n            %home-devtools-packages\n" +
		"            %home-user-packages\n            %home-custom-packages))\n" +
		"   (services\n    (append %home-default-apps-services\n" +
		"            %home-desktop-services\n            %home-essential-services\n" +
		"            %home-tool-services\n            %home-neomacs-service\n" +
		"            %home-dotfiles-services\n            %home-dotfiles-links\n" +
		"            %home-file-extras\n            %home-environment-variables\n" +
		"            %home-telemetry-service\n            %home-font-services\n" +
		"            %base-home-services))))\n"
	writeFile("home.scm", header("home.scm")+
		";; %home 的取值；入口 config.scm 在 %system 之前 (load \"home.scm\")。\n"+
		";; 本文件不自带导入块：它靠入口的 (use-modules …) 求值，见 plan.md §3.4。\n\n"+
		homeBody)

	writeFile("config.scm", buildEntry(sysChunks, tailItems))
	writeMachines()

	fmt.Println("wrote", len(files), "modules + home.scm + config.scm + machines")
}

func header(rel string) string {
	// Only ";;" here: a ";;;" block above a define is its help text, and a
	// file-level ";;;" block becomes the collection title, so a mode line in
	// ";;;" would leak into the UI.
	return ";; -*- mode: scheme; -*-\n" +
		";; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>\n" +
		";;\n;; SPDX-License-Identifier: MIT\n" +
		";; " + rel + "（由 docs/migration/split 从 tangle 产物逐字节切出）\n\n"
}

// importBlock returns the entry's three import forms verbatim, so every module
// re-establishes exactly the binding state the original single file had. The
// tuned import keeps `((gnu packages power) #:hide (tuned))` in its original
// relative position (plan.md R3).
func importBlock() string {
	first, last := -1, -1
	for _, f := range forms(root) {
		switch f.Head() {
		case "use-modules":
			if first < 0 {
				first = f.Start
			}
		case "use-service-modules":
			last = f.End
		}
	}
	if first < 0 || last < 0 {
		panic("import block not found")
	}
	return string(src[first:last]) +
		"\n\n(use-modules ((nongnu packages game-client) #:select (steam)))"
}

func findHead(n *sexp.Node, head string) *sexp.Node {
	if n.Kind != sexp.List {
		return nil
	}
	if n.Head() == head {
		return n
	}
	for _, c := range forms(n) {
		if got := findHead(c, head); got != nil {
			return got
		}
	}
	return nil
}

var sysServiceOrder = []string{
	"%system-console-services",
	"%system-base-daemons",
	"%system-nix-ld-service",
	"%system-substitute-services",
	"%system-udev-services",
	"%system-tuned-service",
	"%system-ppd-switch-service",
	"%system-usb-autosuspend-udev",
	"%system-networking-services",
	"%system-dnsmasq-service",
	"%system-virtualization-services",
	"%system-static-networking",
	"%system-virtlog-service",
	"%system-waydroid-services",
	"%system-kernel-modules-services",
	"%system-sysctl-services",
	"%system-pam-limits",
	"%system-machine-id-service",
	"%system-fs-services",
	"%system-xdg-dirs-service",
	"%system-trash-utab-service",
	"%system-kanata-service",
	"%system-desktop-modifications",
	"%system-block-qq-hosts",
	"%system-bluetooth-service",
	"%system-earlyoom-service",
	"%system-fingerprint-pam",
	"%system-fingerprint-udev",
	"%system-fprintd-service",
	"%system-gamemode-service",
	"%system-gvfs-service",
	"%system-oo7-pam",
	"%system-greetd-service",
	"%system-hibernate-polkit",
	"%system-mysql-service",
	"%system-opentabletdriver-service",
	"%system-rtkit-service",
	"%system-sunshine-service",
	"%system-thermald-service",
	"%system-udisks-service",
	"%system-home-service",
}

var loadOrder = []string{
	"modules/system/file-systems.scm",
	"modules/lib/helpers.scm",
	"modules/packages/custom.scm",
	"modules/system/base.scm",
	"modules/packages/system.scm",
	"modules/system/kernel.scm",
	"modules/system/boot.scm",
	"modules/system/users.scm",
	"modules/system/substitutes.scm",
	"modules/system/networking.scm",
	"modules/system/virtualization.scm",
	"modules/system/hardware.scm",
	"modules/system/base-services.scm",
	"modules/system/fs-services.scm",
	"modules/system/desktop-services.scm",
	"modules/packages/home-desktop.scm",
	"modules/packages/home-terminal.scm",
	"modules/packages/home-devtools.scm",
	"modules/packages/home-user.scm",
	"modules/home/default-apps.scm",
	"modules/home/desktop-services.scm",
	"modules/home/services.scm",
	"modules/home/environment.scm",
	"modules/home/fonts.scm",
	"modules/home/dotfiles.scm",
}

func buildEntry(chunks []*sexp.Node, tailItems []*sexp.Node) string {
	first := root.Define("%mapped-devices-config")
	prefix := string(src[:first.Start])
	// plan.md §2.4 step 0: the selector/accessors load before any use-modules.
	prefix = strings.Replace(prefix, `(load "source/machines.scm")`,
		`(load "modules/machines.scm")`, 1)

	var b strings.Builder
	b.WriteString(";; -*- mode: scheme; -*-\n")
	b.WriteString(";; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>\n")
	b.WriteString(";;\n;; SPDX-License-Identifier: MIT\n\n")
	b.WriteString(";; 入口：纯 Scheme 模块布局（migration/pure-scheme）。\n")
	b.WriteString(";; 纯数据与纯过程在 modules/ 下，(load …) 按 plan.md §2.4 的顺序。\n\n")
	b.WriteString(prefix)
	b.WriteString("\n(load \"source/files/kernel/linux-cachyos.scm\")\n")
	b.WriteString("(use-modules ((nongnu packages game-client) #:select (steam)))\n\n")
	for _, l := range loadOrder {
		fmt.Fprintf(&b, "(load %q)\n", l)
	}
	b.WriteString("(load \"home.scm\")\n\n")
	fmt.Fprintf(&b, "(define %%system-home-service\n  %s)\n\n", text(chunks[19]))
	b.WriteString("(define %system\n  (operating-system\n")
	b.WriteString("   (initrd %system-initrd)\n")
	b.WriteString("   (firmware %system-firmware)\n")
	b.WriteString("   (kernel %system-kernel)\n")
	b.WriteString("   (kernel-arguments %system-kernel-arguments)\n")
	b.WriteString("   (kernel-loadable-modules %system-kernel-loadable-modules)\n")
	b.WriteString("   (timezone %timezone)\n")
	b.WriteString("   (host-name %host-name)\n")
	b.WriteString("   (locale %locale)\n")
	b.WriteString("   (users %system-users)\n")
	b.WriteString("   (bootloader %system-bootloader)\n")
	b.WriteString("   (mapped-devices %mapped-devices-config)\n")
	b.WriteString("   (file-systems %file-systems-config)\n")
	b.WriteString("   (swap-devices %swap-devices)\n")
	b.WriteString("   (packages %system-packages)\n")
	b.WriteString("   (services\n    (append\n")
	for _, n := range sysServiceOrder {
		fmt.Fprintf(&b, "     %s\n", n)
	}
	b.WriteString("     ))\n")
	b.WriteString("   (name-service-switch %name-service-switch)))\n\n")
	b.WriteString("%system\n")
	return b.String()
}

// writeMachines emits the selector/accessors and the per-machine alist from
// source/machines.scm, and turns source/machines.scm into a loader so the
// legacy org tangle and information.scm's fallback keep resolving.
func writeMachines() {
	data, err := os.ReadFile(machines)
	if err != nil {
		panic(err)
	}
	s, err := sexp.Parse(data)
	if err != nil {
		panic(err)
	}
	src = data // text() slices this buffer from here on
	profiles := s.Root.Define("%machine-profiles")
	if profiles == nil {
		panic("%machine-profiles not found")
	}
	pv := forms(profiles)[2]
	entries := forms(pv)[1:]
	if len(entries) != 1 {
		panic(fmt.Sprintf("want 1 machine profile, got %d", len(entries)))
	}
	profileEntries := forms(entries[0])[1:]

	var b strings.Builder
	b.WriteString(";; -*- mode: scheme; -*-\n")
	b.WriteString(";; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>\n")
	b.WriteString(";;\n;; SPDX-License-Identifier: MIT\n")
	b.WriteString(";; modules/machines/redmibook-laptop.scm：本机档案（纯 Guile，任何 use-modules 之前 load）。\n")
	b.WriteString(";; tuned-dir 按 tmp/ 相对书写：旧 tangle（tmp/）直接用，hardware.scm 加 ../ 前缀。\n\n")
	b.WriteString("(define %machine\n  '(")
	for i, e := range profileEntries {
		ef := forms(e)
		key := forms(ef[1])[0].Text // (cons 'id …) -> quote node -> symbol
		valNode := ef[2]
		val := text(valNode)
		if valNode.Kind == sexp.Quote && valNode.Prefix == "'" {
			val = text(valNode.Children[0])
		}
		if i == 0 {
			b.WriteString("\n   ")
		} else {
			b.WriteString("\n   ")
		}
		fmt.Fprintf(&b, "(%s . %s)", key, val)
	}
	b.WriteString("))\n")
	writeFile("modules/machines/redmibook-laptop.scm", b.String())

	var m strings.Builder
	m.WriteString(header("modules/machines.scm"))
	m.WriteString(";; 机器档案选择器与访问器；每机一份 modules/machines/<id>.scm。\n")
	m.WriteString(";; 本文件在 (use-modules …) 之前 load，必须是纯 Guile。\n\n")
	m.WriteString("(define %machine-id \"redmibook-laptop\")\n\n")
	m.WriteString("(load (string-append (dirname (current-filename))\n")
	m.WriteString("                     \"/machines/\" %machine-id \".scm\"))\n\n")
	m.WriteString(";; 档案缺字段时返回 default；不传 default 则返回 #f。\n")
	m.WriteString("(define* (machine-ref key #:optional default)\n")
	m.WriteString("  (let ([pair (assq key %machine)])\n")
	m.WriteString("    (if pair (cdr pair) default)))\n\n")
	m.WriteString(";; 必填字段：缺失即报错，避免静默拿到 #f 后构建出畸形配置。\n")
	m.WriteString("(define (machine-required key)\n")
	m.WriteString("  (let ([value (machine-ref key)])\n")
	m.WriteString("    (unless value\n")
	m.WriteString("      (error \"machines.scm: 机器档案缺少必填字段\" key\n")
	m.WriteString("             \"（档案 id：\" %machine-id \"）\"))\n")
	m.WriteString("    value))\n")
	writeFile("modules/machines.scm", m.String())

	shim := ";; -*- mode: scheme; -*-\n" +
		";; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>\n;;\n;; SPDX-License-Identifier: MIT\n\n" +
		";; 兼容入口：实现已迁到 modules/machines.scm 与 modules/machines/<id>.scm。\n" +
		";; 旧 org tangle（source/config.org）与 information.scm 的兜底仍按本路径 load。\n\n" +
		"(load (string-append (dirname (current-filename)) \"/../modules/machines.scm\"))\n"
	writeFile("source/machines.scm", shim)
}

func writeFile(rel, content string) {
	full := path.Join(repo, rel)
	if err := os.MkdirAll(path.Dir(full), 0o755); err != nil {
		panic(err)
	}
	if err := os.WriteFile(full, []byte(content), 0o644); err != nil {
		panic(err)
	}
}
