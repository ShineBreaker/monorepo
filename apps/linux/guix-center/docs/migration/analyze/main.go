// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Command analyze reads the tangled Guix config and emits docs/migration/map.json.
//
// It parses with internal/sexp (position preserving, no regexes), finds every
// top-level define, the references between them, the symbols that come from
// outside the file, the machine-profile keys consumed through machine-ref /
// machine-required, and the internal shape of %system and %home. The clusters
// (the splitting proposal) are hand-written in clusters.json and merged in, so
// regenerating never loses them.
//
// Usage: go run ./docs/migration/analyze
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

const defaultConfig = "/home/brokenshine/Projects/dotfiles/guix/Guix-configs/tmp/config.scm"

// builtins is Scheme core plus Guile's (ice-9 …) basics: never external
// bindings, so they are not migration-relevant references.
var builtins = map[string]bool{
	"*": true, "+": true, "-": true, "/": true, "1+": true, "-1+": true,
	"<": true, "<=": true, "=": true, ">": true, ">=": true,
	"and": true, "apply": true, "append": true, "append!": true,
	"assoc": true, "assq": true, "assv": true,
	"begin": true, "boolean?": true, "cadr": true, "car": true, "case": true,
	"cdr": true, "cond": true, "cons": true, "cons*": true, "list": true,
	"list*": true, "list-ref": true, "list-tail": true, "length": true,
	"define": true, "define*": true, "define-public": true, "define*-public": true,
	"define-syntax": true, "define-syntax-rule": true, "define-record-type": true,
	"delete": true, "delete-duplicates": true, "display": true, "do": true,
	"else": true, "eq?": true, "equal?": true, "eqv?": true, "error": true,
	"expt": true, "filter": true, "for-each": true, "format": true,
	"getenv": true, "if": true, "integer?": true, "lambda": true, "lambda*": true,
	"let": true, "let*": true, "let*-values": true, "let-values": true,
	"letrec": true, "letrec*": true, "map": true, "memq": true, "member": true,
	"modulo": true, "newline": true, "not": true, "null?": true,
	"null-list?": true, "number->string": true, "number?": true, "or": true,
	"pair?": true, "procedure?": true, "quasiquote": true, "quote": true,
	"quotient": true, "remainder": true, "reverse": true, "set!": true,
	"sort": true, "string->number": true, "string->symbol": true,
	"string-append": true, "string-contains": true, "string-downcase": true,
	"string-for-each": true, "string-index": true, "string-join": true,
	"string-length": true, "string-prefix?": true, "string-split": true,
	"string-suffix?": true, "string-upcase": true, "string=?": true,
	"string?": true, "substring": true, "symbol->string": true, "symbol?": true,
	"throw": true, "unless": true, "unquote": true, "unquote-splicing": true,
	"vector": true, "vector-length": true, "vector-ref": true, "vector?": true,
	"when": true, "while": true, "zero?": true, "assoc-ref": true, "=>": true, "_": true,
	"string-trim": true, "string-trim-right": true, "string-index-right": true,
	"any": true, "every": true, "find": true, "fold": true, "last": true,
	"identity": true, "const": true, "case-lambda": true, "match": true,
	"match-lambda": true, "match-lambda*": true, "match-let": true,
	"receive": true, "values": true, "call-with-values": true,
	"char?": true, "vector-map": true, "make-vector": true, "vector-set!": true,
	"number->string*": true, "string-any": true, "abs": true, "min": true, "max": true,
	"fold-right": true, "remove": true, "append-map": true, "take": true, "drop": true,
	"concatenate": true, "flatten": true, "system": true, "environ": true,
}

// quotePrefixes are the read macros whose interior is data, not code, when
// they appear as 'x. Gexp and quasiquote interiors are still walked.
var dataPrefix = map[string]bool{"'": true}

type define struct {
	Name     string
	Line     int
	EndLine  int
	Kind     string
	Refs     []string
	External []string
}

type defineJSON struct {
	Name             string   `json:"name"`
	Line             int      `json:"line"`
	EndLine          int      `json:"end_line"`
	Kind             string   `json:"kind"`
	Refs             []string `json:"refs"`
	RefsExternal     []string `json:"refs_external"`
	MachineKeys      []string `json:"machine_keys,omitempty"`
	BodySizeLines    int      `json:"size_lines"`
	TopLevelChildren []string `json:"value_fields,omitempty"`
}

type moduleRef struct {
	Module string `json:"module"`
	Form   string `json:"form"`
	Line   int    `json:"line"`
}

type mapJSON struct {
	Source           sourceInfo   `json:"source"`
	Defines          []defineJSON `json:"defines"`
	TopoOrder        []string     `json:"topo_order"`
	Clusters         []cluster    `json:"clusters"`
	ExternalPackages []string     `json:"external_packages"`
	ExternalModules  []string     `json:"external_modules"`
	ModuleRefs       []moduleRef  `json:"module_refs"`
	MachineRefs      []machineRef `json:"machine_refs"`
	MachineConsumers []consumer   `json:"machine_key_consumers"`
	Loads            []loadRef    `json:"loads"`
	Homed            homedRef     `json:"homed"`
	Structure        structure    `json:"structure"`
}

// cluster is one proposed module file. clusters.json is hand written; the
// program fills ExternalRefs and validates the coverage of the defines.
type cluster struct {
	Suggestion   string      `json:"suggestion"`
	Defines      []string    `json:"defines"`
	NewDefines   []newDefine `json:"new_defines,omitempty"`
	Rationale    string      `json:"rationale"`
	ExternalRefs []string    `json:"external_refs,omitempty"`
}

type newDefine struct {
	Name   string `json:"name"`
	Source string `json:"source"`
	Note   string `json:"note,omitempty"`
}

// consumer names the module a machine-profile key is read from.
type consumer struct {
	Key    string `json:"key"`
	Module string `json:"module"`
	Lines  string `json:"lines"`
}

type sourceInfo struct {
	Path              string `json:"path"`
	Lines             int    `json:"lines"`
	DefineCount       int    `json:"define_count"`
	GrepDefineCount   int    `json:"grep_define_count"`
	GrepCommand       string `json:"grep_command"`
	TopoIsTotal       bool   `json:"topo_order_covers_all_defines"`
	ExternalRefCount  int    `json:"external_ref_count"`
	UnresolvedMachine bool   `json:"machine_symbols_treated_external"`
	ClusterNoMiss     bool   `json:"clusters_cover_all_defines_once"`
	ClusteredDefines  int    `json:"clustered_defines"`
	NewDefines        int    `json:"new_define_count"`
}

type machineRef struct {
	Define string   `json:"define"`
	Keys   []string `json:"keys"`
}

type loadRef struct {
	Line int    `json:"line"`
	File string `json:"file"`
}

type homedRef struct {
	Line int    `json:"line"`
	Note string `json:"note"`
}

// structure records the internal shape of the two big defines, so the split
// proposal can name the sections it cuts out.
type structure struct {
	SystemFields []fieldRef     `json:"system_fields"`
	SystemPkgs   []chunkRef     `json:"system_packages_chunks"`
	SystemChunks []chunkRef     `json:"system_services_chunks"`
	SystemSecs   []sectionRef   `json:"system_services"`
	HomeFields   []fieldRef     `json:"home_fields"`
	HomePkgs     []chunkRef     `json:"home_packages_chunks"`
	HomeChunks   []chunkRef     `json:"home_services_chunks"`
	HomeSecs     []sectionRef   `json:"home_services"`
	Helpers      []string       `json:"helpers"`
	Packages     []packageEntry `json:"package_entries"`
}

// chunkRef is one argument of the field's top-level (append …): the coarse
// cut points of the two big defines.
type chunkRef struct {
	Line      int    `json:"line"`
	EndLine   int    `json:"end_line"`
	SizeLines int    `json:"size_lines"`
	Head      string `json:"head"`
	Summary   string `json:"summary"`
}

type fieldRef struct {
	Name      string `json:"name"`
	Line      int    `json:"line"`
	EndLine   int    `json:"end_line"`
	Head      string `json:"head"`
	SizeLines int    `json:"size_lines"`
}

type sectionRef struct {
	Line      int    `json:"line"`
	Text      string `json:"text"`
	Head      string `json:"head"`
	Provision string `json:"provision,omitempty"`
}

type packageEntry struct {
	Where string `json:"where"`
	Line  int    `json:"line"`
	Name  string `json:"name"`
}

func main() {
	path := defaultConfig
	if len(os.Args) > 1 {
		path = os.Args[1]
	}
	out := "docs/migration/map.json"
	if len(os.Args) > 2 {
		out = os.Args[2]
	}

	data, err := os.ReadFile(path)
	must(err)
	src, err := sexp.Parse(data)
	must(err)

	defines, order := collectDefines(src)
	lineOf := func(off int) int { l, _ := src.LineCol(off); return l }

	m := mapJSON{}
	m.Source.Path = path
	m.Source.Lines = strings.Count(string(data), "\n")
	m.Source.DefineCount = len(defines)
	m.Source.GrepCommand = "grep -c '^(define' tmp/config.scm"
	m.Source.GrepDefineCount = countGrepDefines(data)
	m.Source.TopoIsTotal = len(order) == len(defines)

	names := map[string]bool{}
	for _, d := range defines {
		names[d.Name] = true
	}

	external := map[string]bool{}
	for _, d := range defines {
		dj := defineJSON{
			Name:    d.Name,
			Line:    d.Line,
			EndLine: d.EndLine,
			Kind:    d.Kind,
			Refs:    nonNil(d.Refs),
			// refs_external filled below
			MachineKeys:   machineKeys(src, d.Name),
			BodySizeLines: d.EndLine - d.Line + 1,
		}
		dj.RefsExternal = nonNil(d.External)
		for _, e := range d.External {
			external[e] = true
		}
		if d.Name == "%system" || d.Name == "%home" {
			dj.TopLevelChildren = valueFields(src, d.Name)
		}
		m.Defines = append(m.Defines, dj)
	}
	m.TopoOrder = order

	ext := make([]string, 0, len(external))
	for e := range external {
		ext = append(ext, e)
	}
	sort.Strings(ext)
	m.Source.ExternalRefCount = len(ext)

	// external_packages: symbols standing in known package positions, minus
	// the names this very file defines.
	pkgs, pkgEntries := packagePositions(src, names)
	m.ExternalPackages = pkgs
	m.Structure.Packages = pkgEntries

	m.ModuleRefs = moduleRefs(src, lineOf)
	m.ExternalModules = uniqueStrings(m.ModuleRefs)

	for _, d := range m.Defines {
		if len(d.MachineKeys) > 0 {
			m.MachineRefs = append(m.MachineRefs, machineRef{Define: d.Name, Keys: d.MachineKeys})
		}
	}
	if len(m.MachineRefs) == 0 {
		m.MachineRefs = []machineRef{}
	}

	// loads
	for _, f := range src.Root.Forms() {
		if f.Head() != "load" {
			continue
		}
		s := stringArg(f)
		m.Loads = append(m.Loads, loadRef{Line: lineOf(f.Start), File: s})
	}
	m.Source.UnresolvedMachine = true

	// homed: the guix-home-service-type entry.
	for _, f := range src.Root.Forms() {
		if f.Head() != "define" {
			continue
		}
		fs := f.Forms()
		if len(fs) < 2 || fs[1].Text != "%system" {
			continue
		}
		found := findSymbol(fs[2], "guix-home-service-type")
		if found != nil {
			m.Homed = homedRef{Line: lineOf(found.Start), Note: "home-environment 嵌在 guix-home-service-type 里，%home 作为 home-environment 值被系统服务消费"}
		}
	}

	// structure
	sys := findDefine(src, "%system")
	home := findDefine(src, "%home")
	if sys != nil {
		m.Structure.SystemFields = fieldsOf(src, sys, lineOf)
		m.Structure.SystemPkgs = chunksOf(src, sys, "packages", lineOf)
		m.Structure.SystemChunks = chunksOf(src, sys, "services", lineOf)
		m.Structure.SystemSecs = servicesOf(src, sys, lineOf)
	}
	if home != nil {
		m.Structure.HomeFields = fieldsOf(src, home, lineOf)
		m.Structure.HomePkgs = chunksOf(src, home, "packages", lineOf)
		m.Structure.HomeChunks = chunksOf(src, home, "services", lineOf)
		m.Structure.HomeSecs = servicesOf(src, home, lineOf)
	}
	m.Structure.Helpers = []string{"home-daemon-service", "root-daemon-service", "root-one-shot-service"}

	// clusters: hand authored, merged so regeneration keeps them.
	clustersPath := filepath.Join(filepath.Dir(out), "analyze", "clusters.json")
	raw, err := os.ReadFile(clustersPath)
	must(err)
	must(json.Unmarshal(raw, &m.Clusters))

	// enrich every cluster with the external bindings its current defines need,
	// and prove that the 16 defines land in exactly one module file each.
	externalsOf := map[string][]string{}
	for _, d := range m.Defines {
		externalsOf[d.Name] = d.RefsExternal
	}
	placed := map[string]int{}
	for i := range m.Clusters {
		c := &m.Clusters[i]
		uniq := map[string]bool{}
		for _, name := range c.Defines {
			placed[name]++
			for _, e := range externalsOf[name] {
				uniq[e] = true
			}
		}
		var refs []string
		for e := range uniq {
			refs = append(refs, e)
		}
		sort.Strings(refs)
		c.ExternalRefs = refs
	}
	newNames := map[string]int{}
	for i := range m.Clusters {
		for _, nd := range m.Clusters[i].NewDefines {
			newNames[nd.Name]++
		}
	}
	for name, n := range newNames {
		if n != 1 {
			fmt.Fprintf(os.Stderr, "cluster new_defines: %s appears %d times\n", name, n)
			os.Exit(1)
		}
	}
	m.Source.NewDefines = len(newNames)
	for _, d := range m.Defines {
		if placed[d.Name] != 1 {
			fmt.Fprintf(os.Stderr, "cluster coverage: %s appears %d times\n", d.Name, placed[d.Name])
			os.Exit(1)
		}
	}
	m.Source.ClusteredDefines = len(placed)
	m.Source.ClusterNoMiss = len(placed) == len(m.Defines)

	m.MachineConsumers = machineConsumers(src, lineOf)

	blob, err := json.MarshalIndent(m, "", "  ")
	must(err)
	must(os.MkdirAll(filepath.Dir(out), 0o755))
	must(os.WriteFile(out, append(blob, '\n'), 0o644))
	fmt.Printf("wrote %s: %d defines, %d topo_order, %d external refs, %d package symbols, %d modules, %d clusters\n",
		out, len(m.Defines), len(m.TopoOrder), len(ext), len(m.ExternalPackages), len(m.ExternalModules), len(m.Clusters))

	// human-readable section dump on stdout for eyeballing the cut points
	fmt.Print("\n-- system fields --\n")
	for _, f := range m.Structure.SystemFields {
		fmt.Printf("%5d..%-5d %-28s %s\n", f.Line, f.EndLine, f.Name, f.Head)
	}
	fmt.Print("\n-- system services --\n")
	for _, s := range m.Structure.SystemSecs {
		fmt.Printf("%5d %-16s %s\n", s.Line, s.Head, s.Text)
	}
	fmt.Print("\n-- %home fields --\n")
	for _, f := range m.Structure.HomeFields {
		fmt.Printf("%5d..%-5d %-28s %s\n", f.Line, f.EndLine, f.Name, f.Head)
	}
	fmt.Print("\n-- system services chunks --\n")
	for _, c := range m.Structure.SystemChunks {
		fmt.Printf("%5d..%-5d %-14s %s\n", c.Line, c.EndLine, c.Head, c.Summary)
	}
	fmt.Print("\n-- %home packages chunks --\n")
	for _, c := range m.Structure.HomePkgs {
		fmt.Printf("%5d..%-5d %-14s %s\n", c.Line, c.EndLine, c.Head, c.Summary)
	}
	fmt.Print("\n-- %home services chunks --\n")
	for _, c := range m.Structure.HomeChunks {
		fmt.Printf("%5d..%-5d %-14s %s\n", c.Line, c.EndLine, c.Head, c.Summary)
	}
	fmt.Print("\n-- %home services --\n")
	for _, s := range m.Structure.HomeSecs {
		fmt.Printf("%5d %-16s %s\n", s.Line, s.Head, s.Text)
	}
}

// machineModules says which proposed module file consumes which
// machine-profile key; the lines come from the source.
var machineModules = map[string]string{
	"microcode":                 "modules/system/kernel.scm",
	"kernel-hardware-arguments": "modules/system/kernel.scm",
	"host-name":                 "modules/system/base.scm",
	"controller-vid":            "modules/system/hardware.scm",
	"controller-pid":            "modules/system/hardware.scm",
	"sayodevice-vid":            "modules/system/hardware.scm",
	"ichip-vid":                 "modules/system/hardware.scm",
	"ichip-pid":                 "modules/system/hardware.scm",
	"tuned-dir":                 "modules/system/hardware.scm",
	"tuned-profiles":            "modules/system/hardware.scm",
	"ppd-ac":                    "modules/system/hardware.scm",
	"ppd-battery":               "modules/system/hardware.scm",
	"ac-supply-name":            "modules/system/hardware.scm",
	"thermald-adaptive?":        "modules/system/hardware.scm",
	"thermald-ignore-cpuid?":    "modules/system/hardware.scm",
	"cpu-cores":                 "modules/system/substitutes.scm",
	"guix-max-jobs":             "modules/system/substitutes.scm",
	"guix-http-proxy":           "modules/system/substitutes.scm",
}

// machineConsumers finds every machine-ref / machine-required call site and
// attributes it to the module that will own it.
func machineConsumers(src *sexp.Source, lineOf func(int) int) []consumer {
	lines := map[string][]int{}
	var walk func(n *sexp.Node)
	walk = func(n *sexp.Node) {
		if n == nil {
			return
		}
		if n.Kind == sexp.List && (headOfForm(n) == "machine-ref" || headOfForm(n) == "machine-required") {
			fs := n.Forms()
			if len(fs) > 1 {
				k := fs[1]
				if k.Kind == sexp.Quote && len(k.Children) == 1 {
					k = k.Children[0]
				}
				if k.Kind == sexp.Symbol {
					lines[k.Text] = append(lines[k.Text], lineOf(n.Start))
				}
			}
		}
		for _, c := range n.Children {
			walk(c)
		}
	}
	for _, f := range src.Root.Forms() {
		walk(f)
	}
	var out []consumer
	for k, ls := range lines {
		var parts []string
		for _, l := range ls {
			parts = append(parts, strconv.Itoa(l))
		}
		out = append(out, consumer{Key: k, Module: machineModules[k], Lines: strings.Join(parts, ",")})
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Key < out[j].Key })
	return out
}

func countGrepDefines(data []byte) int {
	n := 0
	for _, line := range strings.Split(string(data), "\n") {
		if strings.HasPrefix(line, "(define") {
			n++
		}
	}
	return n
}

func nonNil(s []string) []string {
	if s == nil {
		return []string{}
	}
	return s
}

func uniqueStrings(refs []moduleRef) []string {
	seen := map[string]bool{}
	var out []string
	for _, r := range refs {
		if seen[r.Module] {
			continue
		}
		seen[r.Module] = true
		out = append(out, r.Module)
	}
	return out
}

func stringArg(f *sexp.Node) string {
	fs := f.Forms()
	if len(fs) < 2 || fs[1].Kind != sexp.String {
		return ""
	}
	s, _ := fs[1].Value()
	return s
}

// findHead searches a subtree for the first list whose head is head.
func findHead(n *sexp.Node, head string) *sexp.Node {
	if n == nil {
		return nil
	}
	if n.Kind == sexp.List && headOfForm(n) == head {
		return n
	}
	for _, c := range n.Children {
		if r := findHead(c, head); r != nil {
			return r
		}
	}
	return nil
}

// findSymbol returns the first occurrence of a symbol in the subtree.
func findSymbol(n *sexp.Node, sym string) *sexp.Node {
	if n == nil {
		return nil
	}
	if n.Kind == sexp.Symbol && n.Text == sym {
		return n
	}
	for _, c := range n.Children {
		if r := findSymbol(c, sym); r != nil {
			return r
		}
	}
	return nil
}

func headOfForm(n *sexp.Node) string {
	fs := n.Forms()
	if len(fs) == 0 || fs[0].Kind != sexp.Symbol {
		return ""
	}
	return fs[0].Text
}

func findDefine(src *sexp.Source, name string) *sexp.Node {
	for _, f := range src.Root.Forms() {
		if f.Head() != "define" && f.Head() != "define*" {
			continue
		}
		fs := f.Forms()
		if len(fs) < 2 {
			continue
		}
		n := fs[1]
		if n.Kind == sexp.Symbol && n.Text == name {
			return f
		}
		if n.Kind == sexp.List {
			inner := n.Forms()
			if len(inner) > 0 && inner[0].Text == name {
				return f
			}
		}
	}
	return nil
}

// valueFields lists the field names of an operating-system / home-environment
// value, for the splitting proposal.
func valueFields(src *sexp.Source, name string) []string {
	def := findDefine(src, name)
	if def == nil {
		return nil
	}
	fs := def.Forms()
	if len(fs) < 3 {
		return nil
	}
	value := fs[2]
	if value.Kind == sexp.Quote && len(value.Children) == 1 {
		value = value.Children[0]
	}
	var out []string
	for _, c := range value.Forms() {
		if c.Kind != sexp.List {
			continue
		}
		f := c.Forms()
		if len(f) > 0 && f[0].Kind == sexp.Symbol {
			out = append(out, f[0].Text)
		}
	}
	return out
}

func fieldsOf(src *sexp.Source, def *sexp.Node, lineOf func(int) int) []fieldRef {
	fs := def.Forms()
	if len(fs) < 3 {
		return nil
	}
	value := fs[2]
	if value.Kind == sexp.Quote && len(value.Children) == 1 {
		value = value.Children[0]
	}
	var out []fieldRef
	for _, c := range value.Forms() {
		if c.Kind != sexp.List {
			continue
		}
		f := c.Forms()
		if len(f) == 0 || f[0].Kind != sexp.Symbol {
			continue
		}
		head := ""
		if len(f) > 1 && f[1].Kind == sexp.List {
			head = headOfForm(f[1])
		}
		start := lineOf(c.Start)
		end := lineOf(c.End)
		if end < start {
			end = start
		}
		out = append(out, fieldRef{Name: f[0].Text, Line: start, EndLine: end, Head: head, SizeLines: end - start + 1})
	}
	return out
}

// chunksOf lists the top-level arguments of a field whose value is
// (append …); other values are a single chunk.
func chunksOf(src *sexp.Source, def *sexp.Node, field string, lineOf func(int) int) []chunkRef {
	ret := findHead(def, field)
	if ret == nil {
		return nil
	}
	fs := ret.Forms()
	if len(fs) < 2 {
		return nil
	}
	args := []*sexp.Node{fs[1]}
	if headOfForm(fs[1]) == "append" {
		args = fs[1].Forms()[1:]
	}
	var out []chunkRef
	for _, a := range args {
		start, end := lineOf(a.Start), lineOf(a.End)
		if end < start {
			end = start
		}
		out = append(out, chunkRef{Line: start, EndLine: end, SizeLines: end - start + 1, Head: headOfForm(a), Summary: summarize(a)})
	}
	return out
}

// servicesOf lists the elements of the (services …) field: each one is a cut
// point for a module.
func servicesOf(src *sexp.Source, def *sexp.Node, lineOf func(int) int) []sectionRef {
	ret := findHead(def, "services")
	if ret == nil {
		return nil
	}
	fs := ret.Forms()
	if len(fs) < 2 {
		return nil
	}
	val := fs[1]
	var out []sectionRef
	var walk func(n *sexp.Node)
	walk = func(n *sexp.Node) {
		if n.Kind != sexp.List {
			return
		}
		h := headOfForm(n)
		if h == "append" {
			for _, c := range n.Forms()[1:] {
				walk(c)
			}
			return
		}
		if h == "list" || h == "cons" || h == "cons*" {
			for _, c := range n.Forms()[1:] {
				walk(c)
			}
			return
		}
		if h == "service" || h == "simple-service" || h == "udev-rules-service" ||
			h == "root-daemon-service" || h == "root-one-shot-service" ||
			strings.HasSuffix(h, "-service") || strings.HasSuffix(h, "-rules-service") {
			out = append(out, sectionRef{Line: lineOf(n.Start), Text: summarize(n), Head: h, Provision: provisionOf(n)})
			return
		}
	}
	walk(val)
	return out
}

func summarize(n *sexp.Node) string {
	fs := n.Forms()
	var parts []string
	for i, f := range fs {
		if i == 0 {
			continue
		}
		switch {
		case f.Kind == sexp.Symbol:
			parts = append(parts, f.Text)
		case f.Kind == sexp.Quote && len(f.Children) == 1:
			parts = append(parts, "'"+f.Children[0].Text)
		case f.Kind == sexp.String:
			v, _ := f.Value()
			parts = append(parts, "\""+v+"\"")
		default:
			parts = append(parts, f.Head()+"…")
		}
		if len(parts) >= 2 {
			break
		}
	}
	return strings.Join(parts, " ")
}

func provisionOf(n *sexp.Node) string {
	var found string
	var walk func(x *sexp.Node)
	walk = func(x *sexp.Node) {
		if found != "" || x == nil {
			return
		}
		if x.Kind == sexp.List && headOfForm(x) == "provision" {
			fs := x.Forms()
			if len(fs) > 1 {
				found = summarize(x)
			}
			return
		}
		for _, c := range x.Children {
			walk(c)
		}
	}
	walk(n)
	return found
}

// moduleRefs reads (use-modules …), (use-package-modules …) and
// (use-service-modules …).
func moduleRefs(src *sexp.Source, lineOf func(int) int) []moduleRef {
	var out []moduleRef
	for _, f := range src.Root.Forms() {
		h := f.Head()
		switch h {
		case "use-modules":
			for _, c := range f.Forms()[1:] {
				name := moduleName(c)
				if name != "" {
					out = append(out, moduleRef{Module: name, Form: "use-modules", Line: lineOf(c.Start)})
				}
			}
		case "use-package-modules":
			for _, c := range f.Forms()[1:] {
				if c.Kind == sexp.Symbol {
					out = append(out, moduleRef{Module: "(gnu packages " + c.Text + ")", Form: "use-package-modules", Line: lineOf(c.Start)})
				}
			}
		case "use-service-modules":
			for _, c := range f.Forms()[1:] {
				if c.Kind == sexp.Symbol {
					out = append(out, moduleRef{Module: "(gnu services " + c.Text + ")", Form: "use-service-modules", Line: lineOf(c.Start)})
				}
			}
		}
	}
	return out
}

func moduleName(n *sexp.Node) string {
	if n.Kind == sexp.List {
		var parts []string
		for _, c := range n.Forms() {
			if c.Kind == sexp.Symbol {
				parts = append(parts, c.Text)
			} else {
				break
			}
		}
		if len(parts) == 0 {
			return ""
		}
		return "(" + strings.Join(parts, " ") + ")"
	}
	return ""
}

// collectDefines returns every top-level define with its references, and the
// topological order (referenced first).
func collectDefines(src *sexp.Source) ([]*define, []string) {
	var defs []*define
	lineOf := func(off int) int { l, _ := src.LineCol(off); return l }
	for _, f := range src.Root.Forms() {
		h := f.Head()
		if h != "define" && h != "define*" && h != "define-public" && h != "define*-public" {
			continue
		}
		fs := f.Forms()
		if len(fs) < 2 {
			continue
		}
		d := &define{Line: lineOf(f.Start), EndLine: lineOf(f.End)}
		body := fs[2:]
		switch fs[1].Kind {
		case sexp.Symbol:
			d.Name = fs[1].Text
			// kind from the value's head, or "procedure" for a lambda body
			if len(body) > 0 {
				d.Kind = headOfForm(body[0])
				if d.Kind == "lambda" {
					d.Kind = "procedure"
				}
			}
			if h == "define*" {
				d.Kind = "procedure"
			}
		case sexp.List:
			inner := fs[1].Forms()
			if len(inner) == 0 {
				continue
			}
			d.Name = inner[0].Text
			d.Kind = "procedure"
			body = append([]*sexp.Node{fs[1]}, body...)
		default:
			continue
		}
		if d.Name == "" {
			continue
		}
		defs = append(defs, d)
	}

	names := map[string]bool{}
	for _, d := range defs {
		names[d.Name] = true
	}

	// binders: every name bound anywhere in the file (lambda formals, let
	// bindings, inner defines, match patterns). File-global subtraction avoids
	// needing full scope analysis, and the file has no shadowing of globals.
	binders := map[string]bool{}
	for _, f := range src.Root.Forms() {
		collectBinders(f, binders)
	}

	for _, f := range src.Root.Forms() {
		h := f.Head()
		if h != "define" && h != "define*" && h != "define-public" && h != "define*-public" {
			continue
		}
		fs := f.Forms()
		if len(fs) < 2 {
			continue
		}
		var d *define
		for _, cand := range defs {
			if cand.Line == lineOf(f.Start) {
				d = cand
				break
			}
		}
		if d == nil {
			continue
		}

		syms := map[string]bool{}
		for _, b := range fs[2:] {
			collectSymbols(b, syms, false)
		}
		var refs, ext []string
		for s := range syms {
			switch {
			case names[s]:
				refs = append(refs, s)
			case binders[s], builtins[s], strings.HasPrefix(s, "#:"):
			default:
				ext = append(ext, s)
			}
		}
		sort.Strings(refs)
		sort.Strings(ext)
		d.Refs = refs
		d.External = ext
	}

	// topo sort: referenced defines first, ties by source order.
	byName := map[string]*define{}
	for _, d := range defs {
		byName[d.Name] = d
	}
	state := map[string]int{} // 0 unvisited, 1 visiting, 2 done
	var order []string
	var visit func(name string)
	visit = func(name string) {
		switch state[name] {
		case 1, 2:
			return
		}
		state[name] = 1
		d := byName[name]
		if d != nil {
			for _, r := range d.Refs {
				visit(r)
			}
		}
		state[name] = 2
		order = append(order, name)
	}
	for _, d := range defs {
		visit(d.Name)
	}
	return defs, order
}

func isBinderHead(h string) bool {
	switch h {
	case "define", "define*", "define-public", "define*-public", "define-syntax",
		"define-syntax-rule", "define-record-type", "lambda", "lambda*",
		"named-lambda", "case-lambda", "let", "let*", "letrec", "letrec*",
		"let-values", "let*-values", "letrec-values", "do", "match-let",
		"match-let*", "match-letrec", "with-syntax":
		return true
	}
	return false
}

func collectBinders(n *sexp.Node, out map[string]bool) {
	if n == nil {
		return
	}
	if n.Kind == sexp.Quote {
		if dataPrefix[n.Prefix] {
			return
		}
		for _, c := range n.Children {
			collectBinders(c, out)
		}
		return
	}
	if n.Kind != sexp.List {
		return
	}
	h := headOfForm(n)
	if isBinderHead(h) {
		fs := n.Forms()
		switch h {
		case "lambda", "lambda*", "named-lambda":
			idx := 1
			if h == "named-lambda" {
				idx = 2
			}
			if len(fs) > idx {
				formals(fs[idx], out)
			}
		case "case-lambda":
			for _, c := range fs[1:] {
				cf := c.Forms()
				if len(cf) > 0 {
					formals(cf[0], out)
				}
			}
		case "let", "let*", "letrec", "letrec*", "let-values", "let*-values", "letrec-values":
			idx := 1
			if len(fs) > 1 && fs[1].Kind == sexp.Symbol {
				out[fs[1].Text] = true
				idx = 2
			}
			if len(fs) > idx {
				bindings(fs[idx], out)
			}
		case "do":
			if len(fs) > 1 {
				bindings(fs[1], out)
			}
		case "match-let", "match-let*", "match-letrec":
			idx := 1
			if len(fs) > 1 && fs[1].Kind == sexp.Symbol {
				out[fs[1].Text] = true
				idx = 2
			}
			if len(fs) > idx {
				patternBinds(fs[idx], out)
			}
		case "with-syntax":
			if len(fs) > 1 {
				bindings(fs[1], out)
			}
		default: // define family
			if len(fs) > 1 {
				if fs[1].Kind == sexp.Symbol {
					out[fs[1].Text] = true
				} else {
					formals(fs[1], out)
				}
			}
		}
	}
	for _, c := range n.Children {
		collectBinders(c, out)
	}
}

func formals(n *sexp.Node, out map[string]bool) {
	if n == nil {
		return
	}
	if n.Kind == sexp.Symbol {
		if n.Text != "." {
			out[n.Text] = true
		}
		return
	}
	for _, c := range n.Children {
		switch c.Kind {
		case sexp.Symbol:
			if c.Text != "." {
				out[c.Text] = true
			}
		case sexp.List:
			inner := c.Forms()
			if len(inner) > 0 && inner[0].Kind == sexp.Symbol {
				out[inner[0].Text] = true
			}
		}
	}
}

func bindings(n *sexp.Node, out map[string]bool) {
	if n == nil {
		return
	}
	for _, c := range n.Children {
		if c.Kind != sexp.List {
			continue
		}
		inner := c.Forms()
		if len(inner) > 0 && inner[0].Kind == sexp.Symbol {
			out[inner[0].Text] = true
		}
	}
}

func patternBinds(n *sexp.Node, out map[string]bool) {
	if n == nil {
		return
	}
	if n.Kind == sexp.Symbol {
		if n.Text != "_" && n.Text != "..." && n.Text != "." && !strings.HasPrefix(n.Text, "?") {
			out[n.Text] = true
		}
		return
	}
	for _, c := range n.Children {
		patternBinds(c, out)
	}
}

// collectSymbols gathers the symbols that are actually evaluated: it skips
// quoted data and only follows unquotes inside quasiquote.
func collectSymbols(n *sexp.Node, out map[string]bool, inData bool) {
	if n == nil {
		return
	}
	switch n.Kind {
	case sexp.Symbol:
		if !inData && n.Text != "." && n.Text != "..." {
			out[n.Text] = true
		}
	case sexp.Quote:
		if n.Prefix == "'" {
			return // quoted data: flags, strings, alists entries
		}
		if n.Prefix == "`" {
			for _, c := range n.Children {
				collectSymbols(c, out, true)
			}
			return
		}
		for _, c := range n.Children {
			collectSymbols(c, out, inData)
		}
	case sexp.List:
		// (use-modules …) inside a gexp names its own imports; those are
		// build-time modules, not bindings this file needs.
		switch headOfForm(n) {
		case "use-modules", "use-package-modules", "use-service-modules", "use-system-modules":
			return
		}
		for _, c := range n.Children {
			collectSymbols(c, out, inData)
		}
	}
}

// machineKeys finds the keys consumed through machine-ref / machine-required.
func machineKeys(src *sexp.Source, name string) []string {
	def := findDefine(src, name)
	if def == nil {
		return nil
	}
	keys := map[string]bool{}
	var walk func(n *sexp.Node)
	walk = func(n *sexp.Node) {
		if n == nil {
			return
		}
		if n.Kind == sexp.List && (headOfForm(n) == "machine-ref" || headOfForm(n) == "machine-required") {
			fs := n.Forms()
			if len(fs) > 1 {
				k := fs[1]
				if k.Kind == sexp.Quote && len(k.Children) == 1 {
					k = k.Children[0]
				}
				if k.Kind == sexp.Symbol {
					keys[k.Text] = true
				}
			}
		}
		for _, c := range n.Children {
			walk(c)
		}
	}
	walk(def)
	var out []string
	for k := range keys {
		out = append(out, k)
	}
	sort.Strings(out)
	return out
}

// packagePositions finds symbols that stand where a package object is
// expected: kernel, firmware, packages lists, inputs, file-append arguments.
func packagePositions(src *sexp.Source, local map[string]bool) ([]string, []packageEntry) {
	found := map[string]bool{}
	var entries []packageEntry
	lineOf := func(off int) int { l, _ := src.LineCol(off); return l }
	var walk func(n *sexp.Node, where string)
	var add func(n *sexp.Node, where string)
	add = func(n *sexp.Node, where string) {
		if n == nil {
			return
		}
		if n.Kind == sexp.Symbol {
			if !builtins[n.Text] && !local[n.Text] && !strings.HasPrefix(n.Text, "%") {
				found[n.Text] = true
				entries = append(entries, packageEntry{Where: where, Line: lineOf(n.Start), Name: n.Text})
			}
			return
		}
		if n.Kind == sexp.List {
			h := headOfForm(n)
			if h == "list" || h == "append" || h == "cons" || h == "cons*" || h == "specifications->packages" || h == "specifications->manifest" {
				fs := n.Forms()[1:]
				for _, c := range fs {
					add(c, where)
				}
				return
			}
			if h == "modify-inputs" || h == "package-inputs" || h == "file-append" {
				fs := n.Forms()[1:]
				for _, c := range fs {
					add(c, where)
				}
			}
		}
	}
	walk = func(n *sexp.Node, where string) {
		if n == nil || n.Kind != sexp.List {
			return
		}
		h := headOfForm(n)
		switch h {
		case "operating-system":
			for _, c := range n.Forms()[1:] {
				if c.Kind != sexp.List {
					continue
				}
				f := c.Forms()
				if len(f) < 2 || f[0].Kind != sexp.Symbol {
					continue
				}
				switch f[0].Text {
				case "kernel", "firmware", "kernel-loadable-modules", "packages", "initrd":
					for _, x := range f[1:] {
						add(x, "operating-system/"+f[0].Text)
					}
				}
				walk(c, where)
			}
		case "home-environment":
			for _, c := range n.Forms()[1:] {
				if c.Kind != sexp.List {
					continue
				}
				f := c.Forms()
				if len(f) < 2 || f[0].Kind != sexp.Symbol {
					continue
				}
				if f[0].Text == "packages" {
					for _, x := range f[1:] {
						add(x, "home-environment/packages")
					}
				}
				walk(c, where)
			}
		case "package":
			for _, c := range n.Forms()[1:] {
				if c.Kind != sexp.List {
					continue
				}
				f := c.Forms()
				if len(f) < 2 || f[0].Kind != sexp.Symbol {
					continue
				}
				if f[0].Text == "inputs" || f[0].Text == "native-inputs" || f[0].Text == "propagated-inputs" {
					for _, x := range f[1:] {
						add(x, "package/"+f[0].Text)
					}
				}
			}
		}
		for _, c := range n.Children {
			walk(c, where)
		}
	}
	for _, f := range src.Root.Forms() {
		walk(f, "")
	}
	var pkgs []string
	for p := range found {
		pkgs = append(pkgs, p)
	}
	sort.Strings(pkgs)
	return pkgs, entries
}

func must(err error) {
	if err != nil {
		fmt.Fprintln(os.Stderr, "analyze:", err)
		os.Exit(1)
	}
}
