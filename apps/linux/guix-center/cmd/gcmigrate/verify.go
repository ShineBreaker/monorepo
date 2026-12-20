// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

const (
	// baselineVersion guards the baseline JSON: a newer tool must not read an
	// older baseline as if the fields meant the same thing.
	baselineVersion = 1
	// drvPointsLimit caps the drill-down depth on a pathological .drv graph.
	drvPointsLimit = 64
)

// baseline is the derivation identity of a repository's entry files: the .drv
// path `guix … build -d` printed and the digest of that .drv file. Every
// migration stage is gated on it.
type baseline struct {
	Version   int              `json:"version"`
	Repo      string           `json:"repo"`
	Lock      string           `json:"lock,omitempty"`
	LoadPaths []string         `json:"loadPaths,omitempty"`
	Targets   []baselineTarget `json:"targets"`
}

type baselineTarget struct {
	Kind   string `json:"kind"`
	File   string `json:"file"`
	Drv    string `json:"drv"`
	Digest string `json:"digest"`
}

// verifyPlan is everything one evaluation needs; external commands and entry
// files are both relative to repo.
type verifyPlan struct {
	repo      string
	lock      string
	loadPaths []string
}

// buildTarget is one entry file to evaluate: the system or home half.
type buildTarget struct {
	kind string
	file string
}

// guixArgs is the argv after the guix binary: an optional time-machine lock,
// then the build action with the module search paths.
func (p verifyPlan) guixArgs(t buildTarget) []string {
	var args []string
	if p.lock != "" {
		args = append(args, "time-machine", "-C", p.lock, "--")
	}
	args = append(args, t.kind, "build", "-d")
	for _, dir := range p.loadPaths {
		args = append(args, "-L", dir)
	}
	return append(args, t.file)
}

// runVerify dispatches the three verify modes; exactly one must be selected.
func runVerify(e *env, p parsed) error {
	recordPath, checkPath := p.Str("record"), p.Str("check")
	modes := 0
	for _, on := range []bool{p.FlagSet["datum"], recordPath != "", checkPath != ""} {
		if on {
			modes++
		}
	}
	if modes != 1 {
		return usagef("verify 需要 --record、--check、--datum 三选一（--help 看用法）")
	}
	if p.FlagSet["datum"] {
		if len(p.Positional) != 2 {
			return usagef("--datum 需要两个 .scm 路径：gcmigrate verify --datum 旧.scm 新.scm")
		}
		return compareDatumFiles(e.out, p.Positional[0], p.Positional[1])
	}
	if len(p.Positional) != 0 {
		return usagef("多余的位置参数：%s", strings.Join(p.Positional, " "))
	}
	if recordPath != "" {
		return recordBaseline(e, p, recordPath)
	}
	return checkBaseline(e, p, checkPath)
}

// recordBaseline evaluates every entry file and writes its .drv identity.
func recordBaseline(e *env, p parsed, path string) error {
	plan, err := planFor(p, nil)
	if err != nil {
		return err
	}
	targets, err := recordTargets(plan, p)
	if err != nil {
		return err
	}
	base := baseline{Version: baselineVersion, Repo: plan.repo, Lock: plan.lock, LoadPaths: plan.loadPaths}
	for _, target := range targets {
		drvPath, err := evaluate(e, plan, target)
		if err != nil {
			return err
		}
		digest, err := digestFile(drvPath)
		if err != nil {
			return fmt.Errorf("%s: 无法读取 .drv 内容: %w", target.kind, err)
		}
		base.Targets = append(base.Targets, baselineTarget{
			Kind: target.kind, File: target.file, Drv: drvPath, Digest: digest,
		})
	}
	if _, err := os.Stat(path); err == nil {
		fmt.Fprintf(e.errOut, "注意：覆盖已有基线 %s\n", path)
	}
	if err := writeBaseline(path, base); err != nil {
		return err
	}
	fmt.Fprintf(e.out, "✓ 已记录基线 %s（%d 个目标，仓库 %s）\n", path, len(base.Targets), base.Repo)
	for _, target := range base.Targets {
		fmt.Fprintf(e.out, "  %s %s: %s\n", target.Kind, target.File, target.Drv)
	}
	return nil
}

// checkBaseline re-evaluates every recorded target and reports the first
// divergent .drv it can reach.
func checkBaseline(e *env, p parsed, path string) error {
	base, err := readBaseline(path)
	if err != nil {
		return err
	}
	plan, err := planFor(p, base)
	if err != nil {
		return err
	}
	if plan.repo != base.Repo {
		fmt.Fprintf(e.out, "注意：仓库 %s 与基线记录的 %s 不同，仍按 derivation 逐字比对\n", plan.repo, base.Repo)
	}
	drift := false
	for _, recorded := range base.Targets {
		target := buildTarget{kind: recorded.Kind, file: recorded.File}
		switch recorded.Kind {
		case "system":
			if file := p.Str("entry"); file != "" {
				target.file = file
			}
		case "home":
			if file := p.Str("home"); file != "" {
				target.file = file
			}
		}
		fmt.Fprintf(e.out, "\n== %s（%s）==\n", target.kind, target.file)
		got, err := evaluate(e, plan, target)
		if err != nil {
			return err
		}
		if got == recorded.Drv {
			digest, err := digestFile(got)
			if err != nil {
				return fmt.Errorf("%s: 无法复核 .drv 内容: %w", target.kind, err)
			}
			if digest != recorded.Digest {
				drift = true
				fmt.Fprintf(e.out, "✗ .drv 路径相同但内容摘要不一致：%s\n  基线 %s\n  现场 %s\n", got, recorded.Digest, digest)
				continue
			}
			fmt.Fprintf(e.out, "✓ 与基线逐字相同：%s\n", got)
			continue
		}
		drift = true
		fmt.Fprintf(e.out, "✗ derivation 漂移：\n  基线 %s\n  现场 %s\n", recorded.Drv, got)
		result, drillErr := drill(recorded.Drv, got, 0, map[string]bool{})
		if drillErr != nil {
			fmt.Fprintf(e.out, "  下钻失败：%v\n", drillErr)
			writeDrvPair(e.out, recorded.Drv, got)
			continue
		}
		writeDrift(e.out, result)
	}
	if drift {
		return errors.New("derivation 与基线不一致，迁移未通过门禁")
	}
	fmt.Fprintf(e.out, "\n✓ %d 个目标全部与基线逐字一致\n", len(base.Targets))
	return nil
}

// planFor resolves the repository and the evaluation inputs, falling back to
// the baseline for anything the command line omits.
func planFor(p parsed, base *baseline) (verifyPlan, error) {
	repo := p.Str("repo")
	if repo == "" && base != nil {
		repo = base.Repo
	}
	if repo == "" {
		return verifyPlan{}, usagef("缺少 --repo <dir>")
	}
	abs, err := filepath.Abs(repo)
	if err != nil {
		return verifyPlan{}, err
	}
	info, err := os.Stat(abs)
	if err != nil {
		return verifyPlan{}, fmt.Errorf("仓库不可用: %w", err)
	}
	if !info.IsDir() {
		return verifyPlan{}, fmt.Errorf("%s 不是目录", repo)
	}
	plan := verifyPlan{repo: abs, lock: p.Str("lock"), loadPaths: p.List("load-path")}
	if base != nil {
		if plan.lock == "" {
			plan.lock = base.Lock
		}
		if len(plan.loadPaths) == 0 {
			plan.loadPaths = base.LoadPaths
		}
	}
	return plan, nil
}

// recordTargets picks the entry files to record: an explicit flag must point
// at an existing file, a default one only counts when it exists.
func recordTargets(plan verifyPlan, p parsed) ([]buildTarget, error) {
	var targets []buildTarget
	sides := []struct{ kind, flag, fallback string }{
		{"system", "entry", "config.scm"},
		{"home", "home", "home.scm"},
	}
	for _, side := range sides {
		file := p.Str(side.flag)
		explicit := p.Given(side.flag)
		if file == "" {
			file = side.fallback
		}
		if _, err := os.Stat(filepath.Join(plan.repo, file)); err != nil {
			if explicit {
				return nil, usagef("%s 入口 %s 不可用: %v", side.kind, file, err)
			}
			continue
		}
		targets = append(targets, buildTarget{kind: side.kind, file: file})
	}
	if len(targets) == 0 {
		return nil, usagef("仓库里找不到 config.scm 或 home.scm，用 --entry/--home 指定入口")
	}
	return targets, nil
}

// evaluate prints the exact command line before running it and returns the
// .drv path Guix printed.
func evaluate(e *env, plan verifyPlan, target buildTarget) (string, error) {
	args := plan.guixArgs(target)
	fmt.Fprintf(e.out, "$ %s\n", commandLine("guix", args))
	out, err := e.runner.Run(plan.repo, "guix", args...)
	if err != nil {
		return "", err
	}
	return drvPathFrom(string(out))
}

// drvPathFrom reads the last non-empty line: guix prints the derivation path
// on stdout and may warn before it.
func drvPathFrom(out string) (string, error) {
	lines := strings.Split(strings.TrimSpace(out), "\n")
	for i := len(lines) - 1; i >= 0; i-- {
		line := strings.TrimSpace(lines[i])
		if line == "" {
			continue
		}
		if !strings.HasSuffix(line, ".drv") {
			return "", fmt.Errorf("guix build -d 的最后一行不是 .drv 路径：%q", line)
		}
		return line, nil
	}
	return "", errors.New("guix build -d 没有输出 .drv 路径")
}

func digestFile(path string) (string, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return "", err
	}
	sum := sha256.Sum256(data)
	return "sha256:" + hex.EncodeToString(sum[:]), nil
}

func readBaseline(path string) (*baseline, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	var base baseline
	if err := json.Unmarshal(data, &base); err != nil {
		return nil, fmt.Errorf("%s 不是可读的基线 JSON: %w", path, err)
	}
	if base.Version != baselineVersion {
		return nil, fmt.Errorf("%s 的基线版本 %d 与本工具的 %d 不符", path, base.Version, baselineVersion)
	}
	if len(base.Targets) == 0 {
		return nil, fmt.Errorf("%s 没有记录任何目标", path)
	}
	return &base, nil
}

func writeBaseline(path string, base baseline) error {
	data, err := json.MarshalIndent(base, "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(path, append(data, '\n'), 0o644)
}

// drv is one parsed .drv file: the derivation's own fields plus the .drv
// paths of its inputs, which form the DAG the drill-down walks.
type drv struct {
	Outputs   []drvOutput
	InputDrvs []drvInput
	Platform  string
	Builder   string
	Args      []string
	Env       []drvVar
}

type drvOutput struct {
	Name, Path, Algo, Hash string
}

type drvInput struct {
	Path    string
	Outputs []string
}

type drvVar struct {
	Key, Value string
}

// parseDrv reads one ATerm term
// Derive([outputs],[inputDrvs],platform,builder,args,env). Trailing commas in
// lists are accepted because Nix writes them.
func parseDrv(data []byte) (*drv, error) {
	a := &aterm{data: data}
	if err := a.keyword("Derive"); err != nil {
		return nil, err
	}
	if err := a.punct('('); err != nil {
		return nil, err
	}
	parsed := &drv{}
	if err := a.list(func() error {
		values, err := a.tuple(4)
		if err != nil {
			return err
		}
		parsed.Outputs = append(parsed.Outputs, drvOutput{
			Name: values[0], Path: values[1], Algo: values[2], Hash: values[3],
		})
		return nil
	}); err != nil {
		return nil, err
	}
	if err := a.punct(','); err != nil {
		return nil, err
	}
	if err := a.list(func() error {
		if err := a.punct('('); err != nil {
			return err
		}
		path, err := a.text()
		if err != nil {
			return err
		}
		if err := a.punct(','); err != nil {
			return err
		}
		input := drvInput{Path: path}
		if err := a.list(func() error {
			name, err := a.text()
			if err != nil {
				return err
			}
			input.Outputs = append(input.Outputs, name)
			return nil
		}); err != nil {
			return err
		}
		if err := a.punct(')'); err != nil {
			return err
		}
		parsed.InputDrvs = append(parsed.InputDrvs, input)
		return nil
	}); err != nil {
		return nil, err
	}
	if err := a.punct(','); err != nil {
		return nil, err
	}
	platform, err := a.text()
	if err != nil {
		return nil, err
	}
	parsed.Platform = platform
	if err := a.punct(','); err != nil {
		return nil, err
	}
	builder, err := a.text()
	if err != nil {
		return nil, err
	}
	parsed.Builder = builder
	if err := a.punct(','); err != nil {
		return nil, err
	}
	if err := a.list(func() error {
		arg, err := a.text()
		if err != nil {
			return err
		}
		parsed.Args = append(parsed.Args, arg)
		return nil
	}); err != nil {
		return nil, err
	}
	if err := a.punct(','); err != nil {
		return nil, err
	}
	if err := a.list(func() error {
		if err := a.punct('('); err != nil {
			return err
		}
		key, err := a.text()
		if err != nil {
			return err
		}
		if err := a.punct(','); err != nil {
			return err
		}
		value, err := a.text()
		if err != nil {
			return err
		}
		if err := a.punct(')'); err != nil {
			return err
		}
		parsed.Env = append(parsed.Env, drvVar{Key: key, Value: value})
		return nil
	}); err != nil {
		return nil, err
	}
	if err := a.punct(')'); err != nil {
		return nil, err
	}
	a.skipSpace()
	if a.pos != len(a.data) {
		return nil, a.fail("Derive 之后还有多余内容")
	}
	return parsed, nil
}

// aterm is a minimal reader for the ATerm subset .drv files use.
type aterm struct {
	data []byte
	pos  int
}

func (a *aterm) fail(format string, args ...any) error {
	return fmt.Errorf("drv 解析失败（偏移 %d）: %s", a.pos, fmt.Sprintf(format, args...))
}

func (a *aterm) skipSpace() {
	for a.pos < len(a.data) {
		switch a.data[a.pos] {
		case ' ', '\t', '\n', '\r':
			a.pos++
		default:
			return
		}
	}
}

func (a *aterm) punct(c byte) error {
	a.skipSpace()
	if a.pos >= len(a.data) || a.data[a.pos] != c {
		return a.fail("期待 %q", c)
	}
	a.pos++
	return nil
}

func (a *aterm) keyword(word string) error {
	a.skipSpace()
	if !bytes.HasPrefix(a.data[a.pos:], []byte(word)) {
		return a.fail("期待 %s", word)
	}
	a.pos += len(word)
	return nil
}

func (a *aterm) text() (string, error) {
	a.skipSpace()
	if a.pos >= len(a.data) || a.data[a.pos] != '"' {
		return "", a.fail("期待字符串")
	}
	a.pos++
	var b strings.Builder
	for a.pos < len(a.data) {
		switch c := a.data[a.pos]; c {
		case '"':
			a.pos++
			return b.String(), nil
		case '\\':
			a.pos++
			if a.pos >= len(a.data) {
				return "", a.fail("字符串转义不完整")
			}
			switch a.data[a.pos] {
			case 'n':
				b.WriteByte('\n')
			case 'r':
				b.WriteByte('\r')
			case 't':
				b.WriteByte('\t')
			default:
				b.WriteByte(a.data[a.pos])
			}
			a.pos++
		default:
			b.WriteByte(c)
			a.pos++
		}
	}
	return "", a.fail("字符串未闭合")
}

// list reads [elem, elem, …]; a comma may trail the last element.
func (a *aterm) list(elem func() error) error {
	if err := a.punct('['); err != nil {
		return err
	}
	for {
		a.skipSpace()
		if a.pos >= len(a.data) {
			return a.fail("列表未闭合")
		}
		if a.data[a.pos] == ']' {
			a.pos++
			return nil
		}
		if err := elem(); err != nil {
			return err
		}
		a.skipSpace()
		if a.pos < len(a.data) && a.data[a.pos] == ',' {
			a.pos++
			continue
		}
		if a.pos < len(a.data) && a.data[a.pos] == ']' {
			a.pos++
			return nil
		}
		return a.fail("列表元素之间缺少逗号")
	}
}

// tuple reads a parenthesized row of n strings.
func (a *aterm) tuple(n int) ([]string, error) {
	if err := a.punct('('); err != nil {
		return nil, err
	}
	values := make([]string, 0, n)
	for i := 0; i < n; i++ {
		if i > 0 {
			if err := a.punct(','); err != nil {
				return nil, err
			}
		}
		text, err := a.text()
		if err != nil {
			return nil, err
		}
		values = append(values, text)
	}
	if err := a.punct(')'); err != nil {
		return nil, err
	}
	return values, nil
}

func loadDrv(path string) (*drv, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("读取 .drv 失败 %s: %w", path, err)
	}
	parsed, err := parseDrv(data)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	return parsed, nil
}

// drvName is the derivation name: the file name without .drv and without the
// leading store hash. A changed derivation gets a new store path but keeps
// its name, which is what pairs two .drv graphs.
func drvName(path string) string {
	base := strings.TrimSuffix(filepath.Base(path), ".drv")
	if i := strings.IndexByte(base, '-'); i >= 0 {
		return base[i+1:]
	}
	return base
}

// drillResult is the deepest derivation whose own text differs, with the
// chain of names that reached it, the set difference at that node and the
// branches that could not be read (usually a store path GC'd since baseline).
type drillResult struct {
	OldPath, NewPath string
	Old, New         *drv
	Chain            []string
	Added, Removed   []string
	Unreadable       []string
}

type inputPair struct {
	old, new string
}

// drill walks two .drv DAGs and returns the deepest divergence. Inputs that
// exist on both sides are paired by name and descended; the unpaired rest is
// the set difference reported at the leaf.
func drill(oldPath, newPath string, depth int, seen map[string]bool) (*drillResult, error) {
	if depth > drvPointsLimit {
		return nil, fmt.Errorf("下钻超过 %d 层，停止：%s", drvPointsLimit, oldPath)
	}
	key := oldPath + "\x00" + newPath
	if seen[key] {
		return nil, nil
	}
	seen[key] = true
	oldDrv, err := loadDrv(oldPath)
	if err != nil {
		return nil, err
	}
	newDrv, err := loadDrv(newPath)
	if err != nil {
		return nil, err
	}
	pairs, added, removed := pairInputs(oldDrv.InputDrvs, newDrv.InputDrvs)
	var deepest *drillResult
	var unreadable []string
	for _, pair := range pairs {
		if pair.old == pair.new {
			continue
		}
		sub, err := drill(pair.old, pair.new, depth+1, seen)
		if err != nil {
			// 一个被 GC 的输入分支不该挡住其余分支的下钻。
			unreadable = append(unreadable, err.Error())
			continue
		}
		if sub != nil && (deepest == nil || len(sub.Chain) > len(deepest.Chain)) {
			deepest = sub
		}
	}
	if deepest != nil {
		deepest.Chain = append([]string{drvName(oldPath)}, deepest.Chain...)
		deepest.Unreadable = append(deepest.Unreadable, unreadable...)
		return deepest, nil
	}
	return &drillResult{
		OldPath: oldPath, NewPath: newPath, Old: oldDrv, New: newDrv,
		Chain: []string{drvName(oldPath)}, Added: added, Removed: removed,
		Unreadable: unreadable,
	}, nil
}

// pairInputs pairs two input sets by derivation name; leftovers are the set
// difference.
func pairInputs(oldInputs, newInputs []drvInput) (pairs []inputPair, added, removed []string) {
	oldByName := map[string][]string{}
	for _, input := range oldInputs {
		name := drvName(input.Path)
		oldByName[name] = append(oldByName[name], input.Path)
	}
	for _, input := range newInputs {
		name := drvName(input.Path)
		candidates := oldByName[name]
		if len(candidates) == 0 {
			added = append(added, input.Path)
			continue
		}
		pairs = append(pairs, inputPair{old: candidates[0], new: input.Path})
		oldByName[name] = candidates[1:]
	}
	for _, name := range slices.Sorted(maps.Keys(oldByName)) {
		removed = append(removed, oldByName[name]...)
	}
	return pairs, added, removed
}

// writeDrift prints the located divergence: the drill chain, the set
// difference at the leaf and the leaf's own builder/args/env differences.
func writeDrift(w io.Writer, result *drillResult) {
	fmt.Fprintf(w, "  下钻深度 %d，首个分歧 .drv：\n", len(result.Chain))
	fmt.Fprintf(w, "    链 %s\n", strings.Join(result.Chain, " > "))
	if result.OldPath != result.NewPath {
		fmt.Fprintf(w, "    基线 %s\n    现场 %s\n", result.OldPath, result.NewPath)
	}
	if len(result.Added) > 0 || len(result.Removed) > 0 {
		fmt.Fprintln(w, "  输入集差分：")
		for _, input := range result.Added {
			fmt.Fprintf(w, "    + %s\n", input)
		}
		for _, input := range result.Removed {
			fmt.Fprintf(w, "    - %s\n", input)
		}
	}
	if len(result.Unreadable) > 0 {
		fmt.Fprintln(w, "  未能检查的分支（多半已被 GC）：")
		for _, branch := range result.Unreadable {
			fmt.Fprintf(w, "    %s\n", branch)
		}
	}
	writeDrvFields(w, result.Old, result.New)
}

// writeDrvPair is the fallback when the DAG cannot be walked: compare the two
// top-level derivations field by field.
func writeDrvPair(w io.Writer, oldPath, newPath string) {
	oldDrv, err := loadDrv(oldPath)
	if err != nil {
		fmt.Fprintf(w, "  基线 .drv 不可读：%v\n", err)
		return
	}
	newDrv, err := loadDrv(newPath)
	if err != nil {
		fmt.Fprintf(w, "  现场 .drv 不可读：%v\n", err)
		return
	}
	_, added, removed := pairInputs(oldDrv.InputDrvs, newDrv.InputDrvs)
	fmt.Fprintln(w, "  无法下钻到叶子，按顶层 .drv 报告：")
	for _, input := range added {
		fmt.Fprintf(w, "    + %s\n", input)
	}
	for _, input := range removed {
		fmt.Fprintf(w, "    - %s\n", input)
	}
	writeDrvFields(w, oldDrv, newDrv)
}

// writeDrvFields prints the fields that make two derivations differ, with the
// text window around the first difference for long gexp builders.
func writeDrvFields(w io.Writer, oldDrv, newDrv *drv) {
	if oldDrv.Platform != newDrv.Platform {
		fmt.Fprintf(w, "  platform：%s → %s\n", oldDrv.Platform, newDrv.Platform)
	}
	for _, output := range oldDrv.Outputs {
		other := findOutput(newDrv, output.Name)
		if other == nil {
			fmt.Fprintf(w, "  output %s：现场缺失\n", output.Name)
			continue
		}
		if other.Path != output.Path || other.Hash != output.Hash {
			fmt.Fprintf(w, "  output %s：\n    基线 %s\n    现场 %s\n", output.Name, output.Path, other.Path)
		}
	}
	if oldDrv.Builder != newDrv.Builder {
		at := firstDifference(oldDrv.Builder, newDrv.Builder)
		fmt.Fprintf(w, "  builder（首个差异字节 %d）：\n    基线 %s\n    现场 %s\n",
			at, clipAround(oldDrv.Builder, at), clipAround(newDrv.Builder, at))
	}
	if !slices.Equal(oldDrv.Args, newDrv.Args) {
		oldText, newText := strings.Join(oldDrv.Args, " "), strings.Join(newDrv.Args, " ")
		at := firstDifference(oldText, newText)
		fmt.Fprintf(w, "  args（首个差异字节 %d）：\n    基线 %s\n    现场 %s\n",
			at, clipAround(oldText, at), clipAround(newText, at))
	}
	for _, line := range envDiff(oldDrv.Env, newDrv.Env) {
		fmt.Fprintln(w, line)
	}
}

func findOutput(d *drv, name string) *drvOutput {
	for i := range d.Outputs {
		if d.Outputs[i].Name == name {
			return &d.Outputs[i]
		}
	}
	return nil
}

// envDiff lists the environment keys that differ, sorted, as - baseline and
// + current.
func envDiff(oldEnv, newEnv []drvVar) []string {
	oldValues := map[string]string{}
	for _, kv := range oldEnv {
		oldValues[kv.Key] = kv.Value
	}
	newValues := map[string]string{}
	for _, kv := range newEnv {
		newValues[kv.Key] = kv.Value
	}
	keys := map[string]bool{}
	for key := range oldValues {
		keys[key] = true
	}
	for key := range newValues {
		keys[key] = true
	}
	var lines []string
	for _, key := range slices.Sorted(maps.Keys(keys)) {
		oldValue, oldOK := oldValues[key]
		newValue, newOK := newValues[key]
		switch {
		case !oldOK:
			lines = append(lines, fmt.Sprintf("    + %s=%s", key, clipAround(newValue, 0)))
		case !newOK:
			lines = append(lines, fmt.Sprintf("    - %s=%s", key, clipAround(oldValue, 0)))
		case oldValue != newValue:
			at := firstDifference(oldValue, newValue)
			lines = append(lines,
				fmt.Sprintf("    - %s=%s", key, clipAround(oldValue, at)),
				fmt.Sprintf("    + %s=%s", key, clipAround(newValue, at)))
		}
	}
	if len(lines) == 0 {
		return nil
	}
	return append([]string{"  env 差异："}, lines...)
}

// firstDifference is the byte offset where two strings first differ.
func firstDifference(a, b string) int {
	at := 0
	for at < len(a) && at < len(b) && a[at] == b[at] {
		at++
	}
	return at
}

// clipAround shows text around off: gexp builders run to kilobytes and the
// changed command sits at the diff point, not at either edge.
func clipAround(text string, off int) string {
	const before, after = 60, 180
	start := off - before
	if start < 0 {
		start = 0
	}
	end := off + after
	if end > len(text) {
		end = len(text)
	}
	if start >= end {
		return "(空)"
	}
	out := text[start:end]
	if start > 0 {
		out = "…" + out
	}
	if end < len(text) {
		out += "…"
	}
	return out
}

// datum is one semantic S-expression: trivia is gone, read macros are
// expanded to their named forms, strings hold decoded values and booleans the
// canonical spelling, so two files compare by meaning.
type datum struct {
	form     string // list | vector | bytevector | symbol | number | bool | char | string | file
	atom     string
	children []*datum
	line     int
	col      int
	excerpt  string
}

// datumDiff is the first place two files disagree.
type datumDiff struct {
	Path     []string
	Old, New *datum
	Note     string
}

func buildDatum(src *sexp.Source, n *sexp.Node) *datum {
	line, col := src.LineCol(n.Start)
	d := &datum{line: line, col: col, excerpt: squash(string(src.Data[n.Start:n.End]))}
	switch n.Kind {
	case sexp.List:
		d.form = "list"
		switch n.Prefix {
		case "#":
			d.form = "vector"
		case "#vu8":
			d.form = "bytevector"
		}
		for _, child := range n.Forms() {
			d.children = append(d.children, buildDatum(src, child))
		}
	case sexp.Quote:
		d.form = "list"
		name := n.Prefix
		if expanded, ok := quoteNames[n.Prefix]; ok {
			name = expanded
		}
		d.children = append(d.children, &datum{form: "symbol", atom: name, line: line, col: col, excerpt: n.Prefix})
		for _, child := range n.Children {
			d.children = append(d.children, buildDatum(src, child))
		}
	case sexp.Symbol:
		d.form, d.atom = "symbol", n.Text
	case sexp.Number:
		d.form, d.atom = "number", n.Text
	case sexp.Bool:
		d.form, d.atom = "bool", "#t"
		if n.Text == "#f" || n.Text == "#false" {
			d.atom = "#f"
		}
	case sexp.Char:
		d.form, d.atom = "char", n.Text
	case sexp.String:
		d.form = "string"
		value, _ := n.Value()
		d.atom = value
	default:
		d.form, d.atom = "unknown", n.Text
	}
	return d
}

// quoteNames maps a read macro to the form it abbreviates, so 'x and
// (quote x) compare equal.
var quoteNames = map[string]string{
	"'": "quote", "`": "quasiquote", ",": "unquote", ",@": "unquote-splicing",
}

// compareDatumFiles is the --datum mode: a pure-Go structural comparison that
// needs no Guix process.
func compareDatumFiles(w io.Writer, oldPath, newPath string) error {
	oldSrc, err := parseSchemeFile(oldPath)
	if err != nil {
		return err
	}
	newSrc, err := parseSchemeFile(newPath)
	if err != nil {
		return err
	}
	root := func(path string, src *sexp.Source) *datum {
		d := &datum{form: "file", line: 1, col: 1, excerpt: fmt.Sprintf("%d 个顶层 form", len(src.Root.Forms()))}
		for _, form := range src.Root.Forms() {
			d.children = append(d.children, buildDatum(src, form))
		}
		return d
	}
	diff := compareDatum(root(oldPath, oldSrc), root(newPath, newSrc), nil)
	if diff == nil {
		fmt.Fprintf(w, "✓ datum 等价：%s ≡ %s（%d 个顶层 form，忽略注释与空白）\n",
			oldPath, newPath, len(oldSrc.Root.Forms()))
		return nil
	}
	writeDatumDiff(w, oldPath, newPath, diff)
	return fmt.Errorf("datum 不一致：%s:%d 与 %s:%d", oldPath, diff.Old.line, newPath, diff.New.line)
}

func parseSchemeFile(path string) (*sexp.Source, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	src, err := sexp.Parse(data)
	if err != nil {
		var located *sexp.ParseError
		if errors.As(err, &located) {
			return nil, fmt.Errorf("%s:%d:%d: %s", path, located.Line, located.Col, located.Message)
		}
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	return src, nil
}

func compareDatum(old, new *datum, path []string) *datumDiff {
	if old.form != new.form || old.atom != new.atom {
		return &datumDiff{Path: path, Old: old, New: new}
	}
	for i := 0; i < len(old.children) && i < len(new.children); i++ {
		step := datumStep(old, old.children[i], i)
		if diff := compareDatum(old.children[i], new.children[i], append(path, step)); diff != nil {
			return diff
		}
	}
	if len(old.children) != len(new.children) {
		return &datumDiff{
			Path: path, Old: old, New: new,
			Note: fmt.Sprintf("子表单数量不同：%d vs %d", len(old.children), len(new.children)),
		}
	}
	return nil
}

// datumStep names one child position: a list by its head, a record field with
// a dot, anything else by index.
func datumStep(parent, child *datum, i int) string {
	if child.form == "list" && len(child.children) > 0 && child.children[0].form == "symbol" {
		name := child.children[0].atom
		if parent != nil && parent.form == "list" && i > 0 {
			return "." + name
		}
		return name
	}
	if child.form == "symbol" {
		if i == 0 {
			return child.atom
		}
		return "." + child.atom
	}
	return fmt.Sprintf("[%d]", i)
}

func writeDatumDiff(w io.Writer, oldPath, newPath string, diff *datumDiff) {
	path := "顶层"
	if len(diff.Path) > 0 {
		path = strings.Join(diff.Path, " → ")
	}
	fmt.Fprintf(w, "✗ datum 不一致：%s 与 %s\n", oldPath, newPath)
	fmt.Fprintf(w, "  路径 %s\n", path)
	fmt.Fprintf(w, "  基线 %s:%d:%d  %s\n", oldPath, diff.Old.line, diff.Old.col, diff.Old.excerpt)
	fmt.Fprintf(w, "  现场 %s:%d:%d  %s\n", newPath, diff.New.line, diff.New.col, diff.New.excerpt)
	if diff.Note != "" {
		fmt.Fprintf(w, "  %s\n", diff.Note)
	}
}
