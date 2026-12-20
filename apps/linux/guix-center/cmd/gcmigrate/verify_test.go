// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

// fakeRunner replays recorded command lines: verify needs no Guix daemon.
type fakeRunner struct {
	outputs map[string]string
	calls   []string
	err     error
}

func (f *fakeRunner) Run(dir, name string, args ...string) ([]byte, error) {
	line := commandLine(name, args)
	f.calls = append(f.calls, line)
	if f.err != nil {
		return nil, f.err
	}
	out, ok := f.outputs[line]
	if !ok {
		return nil, fmt.Errorf("fakeRunner 未登记命令: %s（dir=%s）", line, dir)
	}
	return []byte(out), nil
}

// drvFixture renders a .drv file for the drill-down fixtures.
type drvFixture struct {
	output  string
	inputs  []string
	builder string
	args    []string
	env     [][2]string
}

func (f drvFixture) render() string {
	var b strings.Builder
	fmt.Fprintf(&b, "Derive([(\"out\",%q,\"\",\"\")],[", f.output)
	for _, input := range f.inputs {
		fmt.Fprintf(&b, "(%q,[\"out\"]),", input)
	}
	fmt.Fprintf(&b, "],\"x86_64-linux\",%q,[", f.builder)
	for _, arg := range f.args {
		fmt.Fprintf(&b, "%q,", arg)
	}
	b.WriteString("],[")
	for i, kv := range f.env {
		if i > 0 {
			b.WriteString(",")
		}
		fmt.Fprintf(&b, "(%q,%q)", kv[0], kv[1])
	}
	b.WriteString("])")
	return b.String()
}

func writeDrv(t *testing.T, dir, name string, fixture drvFixture) string {
	t.Helper()
	path := filepath.Join(dir, name)
	if err := os.WriteFile(path, []byte(fixture.render()), 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}

func TestParseDrv(t *testing.T) {
	valid := []struct {
		name  string
		data  string
		check func(*testing.T, *drv)
	}{
		{
			name: "标准六段式带尾逗号与换行",
			data: `Derive(
  [("out","/gnu/store/aaa-system","sha256","deadbeef"),("dev","/gnu/store/aaa-system-dev","","")],
  [("/gnu/store/aaa-bash.drv",["out"]),("/gnu/store/aaa-glibc.drv",["out","static"])],
  "x86_64-linux",
  "/gnu/store/aaa-bash/bin/bash",
  ["-e", "(write \"hi\")"],
  [("name","system"),("out","/gnu/store/aaa-system")]
)`,
			check: func(t *testing.T, d *drv) {
				t.Helper()
				if len(d.Outputs) != 2 || d.Outputs[0].Name != "out" || d.Outputs[0].Hash != "deadbeef" || d.Outputs[1].Path != "/gnu/store/aaa-system-dev" {
					t.Fatalf("outputs = %+v", d.Outputs)
				}
				if len(d.InputDrvs) != 2 || !slices.Equal(d.InputDrvs[1].Outputs, []string{"out", "static"}) {
					t.Fatalf("inputDrvs = %+v", d.InputDrvs)
				}
				if d.Platform != "x86_64-linux" || d.Builder != "/gnu/store/aaa-bash/bin/bash" {
					t.Fatalf("platform/builder = %q %q", d.Platform, d.Builder)
				}
				if !slices.Equal(d.Args, []string{"-e", `(write "hi")`}) {
					t.Fatalf("args = %q", d.Args)
				}
				if len(d.Env) != 2 || d.Env[0].Key != "name" || d.Env[1].Value != "/gnu/store/aaa-system" {
					t.Fatalf("env = %+v", d.Env)
				}
			},
		},
		{
			name: "转义与空列表",
			data: `Derive([("out","/a","","")],[],"x86_64-linux","/b\"c\nd",["a\\b"],[("k","v\tw")])`,
			check: func(t *testing.T, d *drv) {
				t.Helper()
				if d.Builder != "/b\"c\nd" {
					t.Fatalf("builder = %q", d.Builder)
				}
				if !slices.Equal(d.Args, []string{`a\b`}) {
					t.Fatalf("args = %q", d.Args)
				}
				if len(d.Env) != 1 || d.Env[0].Value != "v\tw" {
					t.Fatalf("env = %+v", d.Env)
				}
				if len(d.InputDrvs) != 0 {
					t.Fatalf("inputDrvs = %+v", d.InputDrvs)
				}
			},
		},
		{
			name: "仅 out 的最小形态",
			data: `Derive([("out","/gnu/store/x","","")],[("/gnu/store/y.drv",[])],"aarch64-linux","/bin/sh",[],[])`,
			check: func(t *testing.T, d *drv) {
				t.Helper()
				if d.Platform != "aarch64-linux" || len(d.InputDrvs) != 1 || len(d.InputDrvs[0].Outputs) != 0 {
					t.Fatalf("drv = %+v", d)
				}
			},
		},
	}
	for _, tc := range valid {
		t.Run(tc.name, func(t *testing.T) {
			parsed, err := parseDrv([]byte(tc.data))
			if err != nil {
				t.Fatal(err)
			}
			tc.check(t, parsed)
		})
	}

	invalid := []struct{ name, data, want string }{
		{"空文件", "", "期待 Derive"},
		{"缺少左括号", "Derive[", "期待"},
		{"字符串未闭合", `Derive([("out","/a,"","")],[],"p","b",[],[])`, "解析失败"},
		{"缺少逗号", `Derive([("out","/a","","") ("out","/b","","")],[],"p","b",[],[])`, "缺少逗号"},
		{"尾部有多余内容", `Derive([],[],"p","b",[],[]) trailing`, "多余内容"},
	}
	for _, tc := range invalid {
		t.Run(tc.name, func(t *testing.T) {
			if _, err := parseDrv([]byte(tc.data)); err == nil || !strings.Contains(err.Error(), tc.want) {
				t.Fatalf("err = %v, want %q", err, tc.want)
			}
		})
	}
}

func TestDrvNamePairsAcrossStoreHashes(t *testing.T) {
	tests := []struct{ path, want string }{
		{"/gnu/store/0123456789abcdef0123456789abcdef-guix-system.drv", "guix-system"},
		{"/tmp/fixture/etc.drv", "etc"},
		{"/tmp/fixture/abc-b-c.drv", "b-c"},
	}
	for _, tc := range tests {
		if got := drvName(tc.path); got != tc.want {
			t.Fatalf("drvName(%q) = %q, want %q", tc.path, got, tc.want)
		}
	}
}

func TestPairInputsSetDifference(t *testing.T) {
	oldInputs := []drvInput{{Path: "/s/aaa-foo.drv"}, {Path: "/s/aaa-bar.drv"}, {Path: "/s/aaa-baz.drv"}}
	newInputs := []drvInput{{Path: "/s/bbb-foo.drv"}, {Path: "/s/bbb-bar.drv"}, {Path: "/s/bbb-qux.drv"}}
	pairs, added, removed := pairInputs(oldInputs, newInputs)
	if len(pairs) != 2 || pairs[0].old != "/s/aaa-foo.drv" || pairs[0].new != "/s/bbb-foo.drv" {
		t.Fatalf("pairs = %+v", pairs)
	}
	if !slices.Equal(added, []string{"/s/bbb-qux.drv"}) || !slices.Equal(removed, []string{"/s/aaa-baz.drv"}) {
		t.Fatalf("added = %v, removed = %v", added, removed)
	}
}

func TestDrvPathFrom(t *testing.T) {
	tests := []struct {
		name, out, want, wantErr string
	}{
		{"最后一行", "guile: warning: 频道已更新\n/gnu/store/aaa.drv\n", "/gnu/store/aaa.drv", ""},
		{"忽略空行", "/gnu/store/aaa.drv\n\n", "/gnu/store/aaa.drv", ""},
		{"不是 drv", "building\n/gnu/store/aaa\n", "", "不是 .drv 路径"},
		{"空输出", "  \n", "", "没有输出"},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			got, err := drvPathFrom(tc.out)
			if tc.wantErr != "" {
				if err == nil || !strings.Contains(err.Error(), tc.wantErr) {
					t.Fatalf("err = %v, want %q", err, tc.wantErr)
				}
				return
			}
			if err != nil || got != tc.want {
				t.Fatalf("got %q, %v", got, err)
			}
		})
	}
}

func TestVerifyGuixArgs(t *testing.T) {
	plan := verifyPlan{lock: "channel.lock", loadPaths: []string{"lib", "modules"}}
	want := []string{"time-machine", "-C", "channel.lock", "--", "system", "build", "-d", "-L", "lib", "-L", "modules", "config.scm"}
	if got := plan.guixArgs(buildTarget{kind: "system", file: "config.scm"}); !slices.Equal(got, want) {
		t.Fatalf("args = %v, want %v", got, want)
	}
	plain := verifyPlan{}
	want = []string{"home", "build", "-d", "home.scm"}
	if got := plain.guixArgs(buildTarget{kind: "home", file: "home.scm"}); !slices.Equal(got, want) {
		t.Fatalf("args = %v, want %v", got, want)
	}
}

func TestVerifyRecordBaseline(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": "(operating-system)\n", "home.scm": "(home-environment)\n"})
	drvDir := t.TempDir()
	systemDrv := writeDrv(t, drvDir, "aaa-guix-system.drv", drvFixture{output: "/gnu/store/aaa-system", builder: "/gnu/store/aaa-bash"})
	homeDrv := writeDrv(t, drvDir, "aaa-guix-home.drv", drvFixture{output: "/gnu/store/aaa-home", builder: "/gnu/store/aaa-bash"})
	systemCmd := "guix time-machine -C channel.lock -- system build -d -L lib -L modules config.scm"
	homeCmd := "guix time-machine -C channel.lock -- home build -d -L lib -L modules home.scm"
	runner := &fakeRunner{outputs: map[string]string{systemCmd: systemDrv + "\n", homeCmd: homeDrv + "\n"}}
	baselinePath := filepath.Join(t.TempDir(), "baseline.json")

	stdout, stderr, code := runSubcommand(t, runner, "verify", "--record", baselinePath, "--repo", root,
		"--lock", "channel.lock", "-L", "lib", "--load-path", "modules")
	if code != 0 {
		t.Fatalf("exit = %d, stderr = %s", code, stderr)
	}
	if !slices.Equal(runner.calls, []string{systemCmd, homeCmd}) {
		t.Fatalf("calls = %v", runner.calls)
	}
	for _, want := range []string{"$ " + systemCmd, "$ " + homeCmd, "已记录基线"} {
		if !strings.Contains(stdout, want) {
			t.Fatalf("stdout 缺少 %q\n%s", want, stdout)
		}
	}

	data, err := os.ReadFile(baselinePath)
	if err != nil {
		t.Fatal(err)
	}
	var base baseline
	if err := json.Unmarshal(data, &base); err != nil {
		t.Fatal(err)
	}
	if base.Version != baselineVersion || base.Lock != "channel.lock" || !slices.Equal(base.LoadPaths, []string{"lib", "modules"}) {
		t.Fatalf("baseline = %+v", base)
	}
	if base.Repo != root {
		t.Fatalf("repo = %q, want %q", base.Repo, root)
	}
	if len(base.Targets) != 2 {
		t.Fatalf("targets = %+v", base.Targets)
	}
	for _, target := range base.Targets {
		if target.Digest != digestOf(t, target.Drv) {
			t.Fatalf("%s 摘要不符：%+v", target.Kind, target)
		}
	}

	// 重记同一份基线是允许的，但必须明确告知覆盖。
	if _, stderr, code := runSubcommand(t, runner, "verify", "--record", baselinePath, "--repo", root,
		"--lock", "channel.lock", "-L", "lib", "--load-path", "modules"); code != 0 || !strings.Contains(stderr, "覆盖已有基线") {
		t.Fatalf("重复 record exit = %d, stderr = %s", code, stderr)
	}

	// check 复用基线记录的锁与 -L，命令行必须与 record 一致。
	runner.calls = nil
	stdout, stderr, code = runSubcommand(t, runner, "verify", "--check", baselinePath, "--repo", root)
	if code != 0 {
		t.Fatalf("check exit = %d, stderr = %s", code, stderr)
	}
	if !slices.Equal(runner.calls, []string{systemCmd, homeCmd}) {
		t.Fatalf("check calls = %v", runner.calls)
	}
	if !strings.Contains(stdout, "✓ 与基线逐字相同") || !strings.Contains(stdout, "全部与基线逐字一致") {
		t.Fatalf("check 输出不符合预期：%s", stdout)
	}
}

func digestOf(t *testing.T, path string) string {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256(data)
	return "sha256:" + hex.EncodeToString(sum[:])
}

func TestVerifyCheckDetectsDigestMismatch(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": "(operating-system)\n"})
	drvDir := t.TempDir()
	drvPath := writeDrv(t, drvDir, "aaa-guix-system.drv", drvFixture{output: "/gnu/store/aaa-system", builder: "/gnu/store/aaa-bash"})
	command := "guix system build -d config.scm"
	runner := &fakeRunner{outputs: map[string]string{command: drvPath + "\n"}}
	baselinePath := filepath.Join(t.TempDir(), "baseline.json")
	if _, stderr, code := runSubcommand(t, runner, "verify", "--record", baselinePath, "--repo", root); code != 0 {
		t.Fatalf("record exit = %d, stderr = %s", code, stderr)
	}
	tampered := drvFixture{output: "/gnu/store/aaa-system", builder: "/gnu/store/zzz-bash"}
	if err := os.WriteFile(drvPath, []byte(tampered.render()), 0o600); err != nil {
		t.Fatal(err)
	}
	stdout, stderr, code := runSubcommand(t, runner, "verify", "--check", baselinePath, "--repo", root)
	if code != 1 {
		t.Fatalf("check exit = %d, stderr = %s", code, stderr)
	}
	if !strings.Contains(stdout, "内容摘要不一致") || !strings.Contains(stderr, "迁移未通过门禁") {
		t.Fatalf("stdout = %s\nstderr = %s", stdout, stderr)
	}
}

// driftFixture builds two .drv trees that differ at the deepest leaf.
func driftFixture(t *testing.T) (oldRoot, newRoot string) {
	t.Helper()
	oldDir, newDir := t.TempDir(), t.TempDir()
	oldRules := writeDrv(t, oldDir, "aaaa-udev-rules.drv", drvFixture{
		output:  "/gnu/store/aaaa-udev-rules",
		builder: "/gnu/store/aaaa-bash/bin/bash",
		args:    []string{"-e", "(rules old)"},
		env:     [][2]string{{"name", "udev-rules"}, {"rules", "old-rule"}},
		inputs:  []string{filepath.Join(oldDir, "aaaa-legacy.drv")},
	})
	newRules := writeDrv(t, newDir, "bbbb-udev-rules.drv", drvFixture{
		output:  "/gnu/store/bbbb-udev-rules",
		builder: "/gnu/store/bbbb-bash/bin/bash",
		args:    []string{"-e", "(rules new)"},
		env:     [][2]string{{"name", "udev-rules"}, {"rules", "new-rule"}},
		inputs:  []string{filepath.Join(newDir, "bbbb-modern.drv")},
	})
	oldUdev := writeDrv(t, oldDir, "aaaa-udev.drv", drvFixture{
		output: "/gnu/store/aaaa-udev", builder: "/gnu/store/aaaa-bash/bin/bash", inputs: []string{oldRules},
	})
	newUdev := writeDrv(t, newDir, "bbbb-udev.drv", drvFixture{
		output: "/gnu/store/bbbb-udev", builder: "/gnu/store/bbbb-bash/bin/bash", inputs: []string{newRules},
	})
	oldEtc := writeDrv(t, oldDir, "aaaa-etc.drv", drvFixture{
		output: "/gnu/store/aaaa-etc", builder: "/gnu/store/aaaa-bash/bin/bash", inputs: []string{oldUdev},
	})
	newEtc := writeDrv(t, newDir, "bbbb-etc.drv", drvFixture{
		output: "/gnu/store/bbbb-etc", builder: "/gnu/store/bbbb-bash/bin/bash", inputs: []string{newUdev},
	})
	oldRoot = writeDrv(t, oldDir, "aaaa-guix-system.drv", drvFixture{
		output: "/gnu/store/aaaa-guix-system", builder: "/gnu/store/aaaa-bash/bin/bash", inputs: []string{oldEtc},
	})
	newRoot = writeDrv(t, newDir, "bbbb-guix-system.drv", drvFixture{
		output: "/gnu/store/bbbb-guix-system", builder: "/gnu/store/bbbb-bash/bin/bash", inputs: []string{newEtc},
	})
	return oldRoot, newRoot
}

func TestVerifyCheckDrillsToLeafBuilderDiff(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": "(operating-system)\n"})
	oldRoot, newRoot := driftFixture(t)
	baselinePath := filepath.Join(t.TempDir(), "baseline.json")
	record := &fakeRunner{outputs: map[string]string{"guix system build -d config.scm": oldRoot + "\n"}}
	if _, stderr, code := runSubcommand(t, record, "verify", "--record", baselinePath, "--repo", root); code != 0 {
		t.Fatalf("record exit = %d, stderr = %s", code, stderr)
	}

	check := &fakeRunner{outputs: map[string]string{"guix system build -d config.scm": newRoot + "\n"}}
	stdout, stderr, code := runSubcommand(t, check, "verify", "--check", baselinePath, "--repo", root)
	if code != 1 {
		t.Fatalf("check exit = %d, stderr = %s", code, stderr)
	}
	wants := []string{
		"derivation 漂移",
		"下钻深度 4",
		"链 guix-system > etc > udev > udev-rules",
		"+ " + filepath.Join(filepath.Dir(newRoot), "bbbb-modern.drv"),
		"- " + filepath.Join(filepath.Dir(oldRoot), "aaaa-legacy.drv"),
		"builder（首个差异字节",
		"/gnu/store/bbbb-bash/bin/bash",
		"- rules=old-rule",
		"+ rules=new-rule",
	}
	for _, want := range wants {
		if !strings.Contains(stdout, want) {
			t.Fatalf("报告缺少 %q\n%s", want, stdout)
		}
	}
	if !strings.Contains(stderr, "迁移未通过门禁") {
		t.Fatalf("stderr = %s", stderr)
	}
}

func TestVerifyCheckDrillsPastUnreadableBranch(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": "(operating-system)\n"})
	oldDir, newDir := t.TempDir(), t.TempDir()
	oldGone := filepath.Join(oldDir, "aaaa-gone.drv")
	newGone := filepath.Join(newDir, "bbbb-gone.drv")
	oldRules := writeDrv(t, oldDir, "aaaa-udev-rules.drv", drvFixture{
		output: "/gnu/store/aaaa-rules", builder: "/gnu/store/aaaa-bash",
	})
	newRules := writeDrv(t, newDir, "bbbb-udev-rules.drv", drvFixture{
		output: "/gnu/store/bbbb-rules", builder: "/gnu/store/bbbb-bash",
	})
	oldRoot := writeDrv(t, oldDir, "aaaa-guix-system.drv", drvFixture{
		output: "/gnu/store/aaaa-system", builder: "/gnu/store/aaaa-bash",
		inputs: []string{oldRules, oldGone},
	})
	newRoot := writeDrv(t, newDir, "bbbb-guix-system.drv", drvFixture{
		output: "/gnu/store/bbbb-system", builder: "/gnu/store/bbbb-bash",
		inputs: []string{newRules, newGone},
	})
	baselinePath := filepath.Join(t.TempDir(), "baseline.json")
	record := &fakeRunner{outputs: map[string]string{"guix system build -d config.scm": oldRoot + "\n"}}
	if _, stderr, code := runSubcommand(t, record, "verify", "--record", baselinePath, "--repo", root); code != 0 {
		t.Fatalf("record exit = %d, stderr = %s", code, stderr)
	}
	check := &fakeRunner{outputs: map[string]string{"guix system build -d config.scm": newRoot + "\n"}}
	stdout, _, code := runSubcommand(t, check, "verify", "--check", baselinePath, "--repo", root)
	if code != 1 {
		t.Fatalf("check exit = %d", code)
	}
	for _, want := range []string{
		"链 guix-system > udev-rules",
		"未能检查的分支",
		oldGone,
		"/gnu/store/bbbb-bash",
	} {
		if !strings.Contains(stdout, want) {
			t.Fatalf("报告缺少 %q\n%s", want, stdout)
		}
	}
}

func TestVerifyCheckReportsRootSetDifference(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": "(operating-system)\n"})
	dirOld, dirNew := t.TempDir(), t.TempDir()
	oldOnly := filepath.Join(dirOld, "aaaa-foo.drv")
	newOnly := filepath.Join(dirNew, "bbbb-bar.drv")
	oldRoot := writeDrv(t, dirOld, "aaaa-guix-system.drv", drvFixture{
		output: "/gnu/store/aaaa-system", builder: "/gnu/store/aaaa-bash", inputs: []string{oldOnly},
	})
	newRoot := writeDrv(t, dirNew, "bbbb-guix-system.drv", drvFixture{
		output: "/gnu/store/bbbb-system", builder: "/gnu/store/aaaa-bash", inputs: []string{newOnly},
	})
	baselinePath := filepath.Join(t.TempDir(), "baseline.json")
	record := &fakeRunner{outputs: map[string]string{"guix system build -d config.scm": oldRoot + "\n"}}
	if _, stderr, code := runSubcommand(t, record, "verify", "--record", baselinePath, "--repo", root); code != 0 {
		t.Fatalf("record exit = %d, stderr = %s", code, stderr)
	}
	check := &fakeRunner{outputs: map[string]string{"guix system build -d config.scm": newRoot + "\n"}}
	stdout, _, code := runSubcommand(t, check, "verify", "--check", baselinePath, "--repo", root)
	if code != 1 {
		t.Fatalf("check exit = %d", code)
	}
	for _, want := range []string{"下钻深度 1", "+ " + newOnly, "- " + oldOnly, "output out"} {
		if !strings.Contains(stdout, want) {
			t.Fatalf("报告缺少 %q\n%s", want, stdout)
		}
	}
}

func TestVerifyCheckSurvivesUnreadableBaselineDrv(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": "(operating-system)\n"})
	newRoot := writeDrv(t, t.TempDir(), "bbbb-guix-system.drv", drvFixture{
		output: "/gnu/store/bbbb-system", builder: "/gnu/store/bbbb-bash",
	})
	baselinePath := filepath.Join(t.TempDir(), "baseline.json")
	gone := filepath.Join(t.TempDir(), "gone.drv")
	base := baseline{Version: baselineVersion, Repo: root, Targets: []baselineTarget{
		{Kind: "system", File: "config.scm", Drv: gone, Digest: "sha256:0"},
	}}
	if err := writeBaseline(baselinePath, base); err != nil {
		t.Fatal(err)
	}
	check := &fakeRunner{outputs: map[string]string{"guix system build -d config.scm": newRoot + "\n"}}
	stdout, _, code := runSubcommand(t, check, "verify", "--check", baselinePath, "--repo", root)
	if code != 1 {
		t.Fatalf("check exit = %d", code)
	}
	if !strings.Contains(stdout, "下钻失败") || !strings.Contains(stdout, "基线 .drv 不可读") {
		t.Fatalf("报告缺少下钻失败说明：%s", stdout)
	}
}

func TestVerifyRejectsBrokenBaseline(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": "(operating-system)\n"})
	runner := &fakeRunner{}
	badJSON := filepath.Join(t.TempDir(), "bad.json")
	if err := os.WriteFile(badJSON, []byte("{"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, _, code := runSubcommand(t, runner, "verify", "--check", badJSON, "--repo", root); code != 1 {
		t.Fatalf("损坏 JSON exit = %d", code)
	}
	oldVersion := filepath.Join(t.TempDir(), "old.json")
	data, _ := json.Marshal(baseline{Version: baselineVersion + 1, Repo: root, Targets: []baselineTarget{{Kind: "system"}}})
	if err := os.WriteFile(oldVersion, data, 0o600); err != nil {
		t.Fatal(err)
	}
	_, stderr, code := runSubcommand(t, runner, "verify", "--check", oldVersion, "--repo", root)
	if code != 1 || !strings.Contains(stderr, "基线版本") {
		t.Fatalf("版本不符 exit = %d, stderr = %s", code, stderr)
	}
}

func TestVerifyRecordFailsClosed(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": "(operating-system)\n"})
	baselinePath := filepath.Join(t.TempDir(), "baseline.json")
	runner := &fakeRunner{err: errors.New("guix: 频道不可用")}
	_, stderr, code := runSubcommand(t, runner, "verify", "--record", baselinePath, "--repo", root)
	if code != 1 || !strings.Contains(stderr, "频道不可用") {
		t.Fatalf("exit = %d, stderr = %s", code, stderr)
	}
	if _, err := os.Stat(baselinePath); !errors.Is(err, os.ErrNotExist) {
		t.Fatal("失败的 record 仍写出了基线")
	}
	if _, stderr, code := runSubcommand(t, runner, "verify", "--record", baselinePath, "--repo", writeRepo(t, nil)); code != 2 {
		t.Fatalf("空仓库 exit = %d, stderr = %s", code, stderr)
	}
}

const datumBase = `(operating-system
  (host-name "laptop")
  (services (list (service openssh-service-type))))
`

func TestVerifyDatumEquivalence(t *testing.T) {
	oldFile := filepath.Join(t.TempDir(), "old.scm")
	newFile := filepath.Join(t.TempDir(), "new.scm")
	// 注释、空白、引号糖、布尔拼写与字符串转义都不改变 datum。
	if err := os.WriteFile(oldFile, []byte(datumBase), 0o600); err != nil {
		t.Fatal(err)
	}
	var b strings.Builder
	b.WriteString(";; 迁移后同一棵树\n\n")
	b.WriteString("(operating-system\n")
	b.WriteString("    (host-name \"lap\" \"top\")\n")
	b.WriteString("    (services (list (service openssh-service-type))))\n")
	if err := os.WriteFile(newFile, []byte(b.String()), 0o600); err != nil {
		t.Fatal(err)
	}
	stdout, stderr, code := runSubcommand(t, nil, "verify", "--datum", oldFile, newFile)
	if code != 1 {
		t.Fatalf("字符串拼接不同应判定不一致：exit = %d\n%s%s", code, stdout, stderr)
	}

	if err := os.WriteFile(newFile, []byte(strings.Replace(datumBase, "(operating-system\n", "(operating-system ; 行尾注释\n", 1)), 0o600); err != nil {
		t.Fatal(err)
	}
	stdout, stderr, code = runSubcommand(t, nil, "verify", "--datum", oldFile, newFile)
	if code != 0 {
		t.Fatalf("仅注释不同应等价：exit = %d\n%s%s", code, stdout, stderr)
	}
	if !strings.Contains(stdout, "datum 等价") {
		t.Fatalf("stdout = %s", stdout)
	}
}

func TestVerifyDatumQuoteSugarAndBooleans(t *testing.T) {
	sugar := filepath.Join(t.TempDir(), "sugar.scm")
	plain := filepath.Join(t.TempDir(), "plain.scm")
	if err := os.WriteFile(sugar, []byte("(list 'a #t 1)\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(plain, []byte("(list (quote a) #true 1)\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if stdout, stderr, code := runSubcommand(t, nil, "verify", "--datum", sugar, plain); code != 0 {
		t.Fatalf("引号糖与布尔拼写应等价：exit = %d\n%s%s", code, stdout, stderr)
	}
}

func TestVerifyDatumReportsFirstDifference(t *testing.T) {
	oldFile := filepath.Join(t.TempDir(), "old.scm")
	newFile := filepath.Join(t.TempDir(), "new.scm")
	if err := os.WriteFile(oldFile, []byte(datumBase), 0o600); err != nil {
		t.Fatal(err)
	}
	changed := strings.Replace(datumBase, `"laptop"`, `"desktop"`, 1)
	if err := os.WriteFile(newFile, []byte(changed), 0o600); err != nil {
		t.Fatal(err)
	}
	stdout, stderr, code := runSubcommand(t, nil, "verify", "--datum", oldFile, newFile)
	if code != 1 {
		t.Fatalf("exit = %d", code)
	}
	for _, want := range []string{
		"datum 不一致",
		"路径 operating-system → .host-name",
		"old.scm:2:14",
		"new.scm:2:14",
		`"laptop"`,
		`"desktop"`,
	} {
		if !strings.Contains(stdout, want) {
			t.Fatalf("报告缺少 %q\n%s", want, stdout)
		}
	}
	if !strings.Contains(stderr, "datum 不一致") {
		t.Fatalf("stderr = %s", stderr)
	}
}

func TestVerifyDatumReportsFormCountMismatch(t *testing.T) {
	oldFile := filepath.Join(t.TempDir(), "old.scm")
	newFile := filepath.Join(t.TempDir(), "new.scm")
	if err := os.WriteFile(oldFile, []byte("(define %a 1)\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(newFile, []byte("(define %a 1)\n(define %b 2)\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	stdout, _, code := runSubcommand(t, nil, "verify", "--datum", oldFile, newFile)
	if code != 1 || !strings.Contains(stdout, "子表单数量不同：1 vs 2") {
		t.Fatalf("exit = %d\n%s", code, stdout)
	}
}

func TestVerifyUsageErrors(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": "(operating-system)\n"})
	a := filepath.Join(root, "config.scm")
	tests := [][]string{
		{"verify"},
		{"verify", "--record", "b.json", "--check", "b.json", "--repo", root},
		{"verify", "--datum"},
		{"verify", "--datum", a},
		{"verify", "--record", "b.json"},
		{"verify", "--record", "b.json", "--repo", root, "extra"},
		{"verify", "--check", "b.json", "--repo", root, "--bogus"},
	}
	for _, args := range tests {
		_, stderr, code := runSubcommand(t, nil, args...)
		if code != 2 {
			t.Fatalf("%v exit = %d, stderr = %s", args, code, stderr)
		}
	}
	// 缺失文件是运行失败而不是用法错误。
	if _, _, code := runSubcommand(t, nil, "verify", "--datum", a, filepath.Join(root, "nope.scm")); code != 1 {
		t.Fatalf("缺失 datum 文件 exit = %d", code)
	}
}
