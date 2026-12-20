// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"

	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/priv"
)

// plan is a plan of a repository that has a lock file and a home entry.
func testPlan() Plan {
	return Plan{
		Guix:            "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-guix-1.5.0/bin/guix",
		Lock:            "/home/user/config/channel.lock",
		Entry:           "/home/user/config/tmp/config.scm",
		HomeEntry:       "/home/user/config/tmp/home.scm",
		KeepGenerations: 20,
		SystemFlags:     []string{"--allow-downgrades", "--fallback", "--no-kexec"},
		Dir:             "/home/user/config",
	}
}

func join(argv ...string) string { return strings.Join(argv, " ") }

func TestTimemachine(t *testing.T) {
	plan := testPlan()
	cases := []struct {
		name string
		plan Plan
		args []string
		want string
	}{
		{"with lock", plan, []string{"gc", "--free-space"},
			"/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-guix-1.5.0/bin/guix time-machine -C /home/user/config/channel.lock -- gc --free-space"},
		{"without lock", Plan{Guix: "/gnu/store/g/bin/guix"}, []string{"system", "reconfigure", "/tmp/c.scm"},
			"/gnu/store/g/bin/guix system reconfigure /tmp/c.scm"},
		{"no arguments", plan, nil,
			"/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-guix-1.5.0/bin/guix time-machine -C /home/user/config/channel.lock --"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got := join(tc.plan.Timemachine(tc.args...)...); got != tc.want {
				t.Fatalf("Timemachine = %q, want %q", got, tc.want)
			}
		})
	}
}

func TestSelectedGeneration(t *testing.T) {
	p := testPlan()
	for _, tc := range []struct {
		layer guixstate.Layer
		n     int
		want  string
	}{
		{guixstate.Home, 3, p.Guix + " home switch-generation 3"},
		{guixstate.System, 3, p.Guix + " time-machine -C " + p.Lock + " -- system switch-generation 3"},
		{"unknown", 3, ""}, {guixstate.Home, 0, ""},
	} {
		argv, err := p.SwitchGeneration(tc.layer, tc.n)
		if join(argv...) != tc.want || (err != nil) != (tc.want == "") {
			t.Fatalf("%s %d: argv %q, err %v", tc.layer, tc.n, argv, err)
		}
	}
}

func TestCommand(t *testing.T) {
	plan := testPlan()
	withoutLock := plan
	withoutLock.Lock = ""
	withoutHome := plan
	withoutHome.HomeEntry = ""
	cases := []struct {
		name string
		plan Plan
		step Step
		want string
	}{
		{"check runs nothing", plan, Check, ""},
		{"unknown step", plan, Step("nope"), ""},
		{"dry run with lock", plan, DryRun,
			plan.Guix + " time-machine -C " + plan.Lock + " -- system build " + plan.Entry + " --dry-run"},
		{"build with lock", plan, Build,
			plan.Guix + " time-machine -C " + plan.Lock + " -- system build " + plan.Entry},
		{"home with lock", plan, Home,
			plan.Guix + " time-machine -C " + plan.Lock + " -- home reconfigure " + plan.HomeEntry},
		{"system with lock and flags", plan, System,
			plan.Guix + " time-machine -C " + plan.Lock + " -- system reconfigure " + plan.Entry +
				" --allow-downgrades --fallback --no-kexec"},
		{"dry run without lock", withoutLock, DryRun,
			plan.Guix + " system build " + plan.Entry + " --dry-run"},
		{"build without lock", withoutLock, Build,
			plan.Guix + " system build " + plan.Entry},
		{"home without lock", withoutLock, Home,
			plan.Guix + " home reconfigure " + plan.HomeEntry},
		{"system without lock", withoutLock, System,
			plan.Guix + " system reconfigure " + plan.Entry +
				" --allow-downgrades --fallback --no-kexec"},
		{"home without entry", withoutHome, Home, ""},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got := tc.plan.Command(tc.step)
			if tc.want == "" {
				if got != nil {
					t.Fatalf("Command(%s) = %q, want nil", tc.step, join(got...))
				}
				return
			}
			if join(got...) != tc.want {
				t.Fatalf("Command(%s) = %q, want %q", tc.step, join(got...), tc.want)
			}
		})
	}
}

// gens builds system generations, newest first, as guixstate lists them.
func gens(numbers ...int) []guixstate.Generation {
	out := make([]guixstate.Generation, 0, len(numbers))
	for i, n := range numbers {
		out = append(out, guixstate.Generation{Layer: guixstate.System, Number: n, Current: i == 0})
	}
	return out
}

func TestPruneCommand(t *testing.T) {
	plan := testPlan()
	cases := []struct {
		name  string
		keep  int
		gens  []guixstate.Generation
		flags string // the delete-generations arguments, "" for no command
	}{
		{"keep zero keeps all", 0, gens(9, 8, 7), ""},
		{"no generation data", 2, nil, ""},
		{"empty generation list", 2, gens(), ""},
		{"within the limit", 3, gens(9, 8, 7), ""},
		{"under the limit", 20, gens(9, 8, 7), ""},
		{"over the limit", 2, gens(5, 4, 3, 2), "2,3"},
		{"gaps in the numbers", 2, gens(31, 30, 29, 28), "28,29"},
		{"current generation is stale", 1, gens(3, 2, 1), "1,2"},
		{"generation zero is never named", 1, gens(2, 1, 0), "1"},
		{"only the current one is stale", 1, gens(1), ""},
		{"duplicate numbers", 2, gens(4, 3, 3), "3"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			plan.KeepGenerations = tc.keep
			argv := plan.PruneCommand(tc.gens)
			if tc.flags == "" {
				if argv != nil {
					t.Fatalf("PruneCommand = %q, want nil", join(argv...))
				}
				return
			}
			want := plan.Guix + " time-machine -C " + plan.Lock + " -- system delete-generations " + tc.flags
			if join(argv...) != want {
				t.Fatalf("PruneCommand = %q, want %q", join(argv...), want)
			}
		})
	}
}

// TestPruneKeepsCurrentAndZero states the two cases where the command
// would name a generation guix refuses to delete, so that nothing is run.
func TestPruneKeepsCurrentAndZero(t *testing.T) {
	plan := testPlan()
	plan.KeepGenerations = 1
	plan.Guix = "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-guix-1.5.0/bin/guix"
	if argv := plan.PruneCommand(gens(1)); argv != nil {
		t.Fatalf("PruneCommand = %q, want nil when only the current generation is over the limit", join(argv...))
	}
	if argv := plan.PruneCommand(gens(0)); argv != nil {
		t.Fatalf("PruneCommand = %q, want nil when only generation 0 is over the limit", join(argv...))
	}
}

// whitelistedGuix returns the guix of this machine that the helper's
// whitelist accepts. The whitelist resolves a program through its
// symlinks and reads the name there, so the profile's guix symlinks
// (~/.config/guix/current/bin/guix, /run/current-system/profile/bin/guix)
// resolve to a store file named guix-command and are refused; the home
// profile keeps a regular bin/guix, which is accepted. A machine with
// neither cannot run the test.
var (
	whitelistedOnce sync.Once
	whitelistedPath string
)

func whitelistedGuix(t *testing.T) string {
	t.Helper()
	whitelistedOnce.Do(func() {
		home, _ := os.UserHomeDir()
		whitelistedPath = findWhitelistedGuix(home)
	})
	if whitelistedPath == "" {
		t.Skip("本机没有白名单能接受的 guix 路径")
	}
	t.Logf("白名单接受的 guix: %s", whitelistedPath)
	return whitelistedPath
}

func findWhitelistedGuix(home string) string {
	candidates := []string{guixstate.GuixPath(), "/run/current-system/profile/bin/guix"}
	if home != "" {
		candidates = append(candidates, filepath.Join(home, ".guix-home", "profile", "bin", "guix"))
	}
	// The profile's guix is a symlink to a store file named guix-command,
	// which the whitelist reads as the program's name and refuses; a guix
	// package's own bin/guix is a regular file and passes.
	if store, err := filepath.Glob("/gnu/store/*-guix-*/bin/guix"); err == nil {
		candidates = append(candidates, store...)
	}
	for _, guix := range candidates {
		if guix == "" {
			continue
		}
		if err := (priv.Request{Argv: []string{guix, "system", "roll-back"}}).Validate(); err == nil {
			return guix
		}
	}
	return ""
}

// TestPlanCommandsWhitelisted checks every command the pipeline runs as
// root against the helper's whitelist, with the guix of this machine and
// real files. The whitelist resolves the program and every file
// argument, so this is the same check the helper will make.
func TestPlanCommandsWhitelisted(t *testing.T) {
	guix := whitelistedGuix(t)
	dir := t.TempDir()
	lock := filepath.Join(dir, "channel.lock")
	entry := filepath.Join(dir, "config.scm")
	home := filepath.Join(dir, "home.scm")
	for _, f := range []string{lock, entry, home} {
		if err := os.WriteFile(f, []byte("()\n"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	modules := filepath.Join(dir, "modules")
	if err := os.MkdirAll(modules, 0o755); err != nil {
		t.Fatal(err)
	}
	plan := Plan{
		Guix:            guix,
		Lock:            lock,
		Entry:           entry,
		HomeEntry:       home,
		KeepGenerations: 2,
		SystemFlags:     []string{"--allow-downgrades", "--fallback", "--no-kexec"},
		LoadPaths:       []string{modules, "", modules},
		Dir:             dir,
	}
	env := []string{"GUIX_CONFIG_ROOT=" + dir}
	// Home runs unprivileged, as blue's home does, and the whitelist does
	// not know guix home at all; only the privileged steps are checked.
	for _, step := range []Step{DryRun, Build, System} {
		argv := plan.Command(step)
		if len(argv) == 0 {
			t.Fatalf("Command(%s) is empty", step)
		}
		if err := (priv.Request{Argv: argv, Dir: plan.Dir, Env: env}).Validate(); err != nil {
			t.Errorf("%s: 白名单拒绝 %q: %v", step, join(argv...), err)
		}
	}
	prune := plan.PruneCommand(gens(4, 3, 2))
	if prune == nil {
		t.Fatal("PruneCommand is empty with generations over the limit")
	}
	if err := (priv.Request{Argv: prune, Dir: plan.Dir, Env: env}).Validate(); err != nil {
		t.Errorf("修剪: 白名单拒绝 %q: %v", join(prune...), err)
	}
	// The lock is what makes a channel-locked command reproducible; the
	// whitelist must refuse it when it is not a real file.
	missing := plan
	missing.Lock = filepath.Join(dir, "missing.lock")
	if err := (priv.Request{Argv: missing.Command(System), Dir: dir, Env: env}).Validate(); err == nil {
		t.Fatal("白名单接受了不存在的锁文件")
	}
	// -L stays inside the repository: a directory next to it is refused.
	outside := t.TempDir()
	stray := plan
	stray.LoadPaths = []string{outside}
	for _, step := range []Step{Build, System} {
		if err := (priv.Request{Argv: stray.Command(step), Dir: dir, Env: env}).Validate(); err == nil {
			t.Errorf("%s: 白名单接受了仓库外的 -L 目录", step)
		}
	}
	// And it must keep refusing what no step of the plan asks for.
	if err := (priv.Request{Argv: []string{guix, "shell", "python"}, Dir: dir}).Validate(); err == nil {
		t.Fatal("白名单接受了 guix shell")
	}
}

// TestCommandLoadPaths checks that a plan's -L directories reach every step
// that evaluates a config, in declaration order and without repeats, and that
// a plan with none builds the argv it built before.
func TestCommandLoadPaths(t *testing.T) {
	plan := testPlan()
	plan.LoadPaths = []string{"/home/user/config", "/home/user/config/modules", "", "/home/user/config"}
	const paths = " -L /home/user/config -L /home/user/config/modules"
	cases := []struct {
		name string
		plan Plan
		step Step
		want string
	}{
		{"dry run", plan, DryRun,
			plan.Guix + " time-machine -C " + plan.Lock + " -- system build " + plan.Entry + " --dry-run" + paths},
		{"build", plan, Build,
			plan.Guix + " time-machine -C " + plan.Lock + " -- system build " + plan.Entry + paths},
		{"home", plan, Home,
			plan.Guix + " time-machine -C " + plan.Lock + " -- home reconfigure " + plan.HomeEntry + paths},
		{"system", plan, System,
			plan.Guix + " time-machine -C " + plan.Lock + " -- system reconfigure " + plan.Entry +
				" --allow-downgrades --fallback --no-kexec" + paths},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got := join(tc.plan.Command(tc.step)...); got != tc.want {
				t.Fatalf("Command(%s) = %q, want %q", tc.step, got, tc.want)
			}
		})
	}

	// A repository that declares no load paths plans exactly as before: nil
	// and empty lists both add nothing to the argv.
	plain := testPlan()
	empty := testPlan()
	empty.LoadPaths = []string{}
	for _, step := range []Step{DryRun, Build, Home, System} {
		if got, want := join(empty.Command(step)...), join(plain.Command(step)...); got != want {
			t.Errorf("Command(%s) = %q, want %q", step, got, want)
		}
	}

	// An embedded Home runs no separate home reconfigure, load paths or not.
	embedded := plan
	embedded.HomeEntry = ""
	if argv := embedded.Command(Home); argv != nil {
		t.Fatalf("内嵌 Home 生成了 %q, want nil", join(argv...))
	}
}

func TestCommandStepFlags(t *testing.T) {
	plan := testPlan()
	plan.BuildFlags = []string{"--fallback"}
	plan.HomeFlags = []string{"--allow-downgrades", "--fallback"}
	plan.LoadPaths = []string{"/home/user/config/modules"}
	prefix := plan.Guix + " time-machine -C " + plan.Lock + " -- "
	cases := []struct {
		name string
		plan Plan
		step Step
		want string
	}{
		{"build with flags and load paths", plan, Build,
			prefix + "system build " + plan.Entry + " --fallback -L /home/user/config/modules"},
		{"home with flags and load paths", plan, Home,
			prefix + "home reconfigure " + plan.HomeEntry + " --allow-downgrades --fallback -L /home/user/config/modules"},
		{"dry run takes no flags", plan, DryRun,
			prefix + "system build " + plan.Entry + " --dry-run -L /home/user/config/modules"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got := join(tc.plan.Command(tc.step)...); got != tc.want {
				t.Fatalf("Command(%s) = %q, want %q", tc.step, got, tc.want)
			}
		})
	}
}

func TestPruneHomeCommand(t *testing.T) {
	plan := testPlan()
	cases := []struct {
		name string
		keep int
		gens []guixstate.Generation
		want string // the command, "" for none
	}{
		{"keep zero keeps all", 0, gens(9, 8, 7), ""},
		{"within the limit", 3, gens(9, 8, 7), ""},
		{"over the limit", 2, gens(5, 4, 3, 2), plan.Guix + " home delete-generations 2,3"},
		{"current and generation zero are never named", 1, gens(3, 1, 0), plan.Guix + " home delete-generations 1"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			plan.KeepGenerations = tc.keep
			got := plan.PruneHomeCommand(tc.gens)
			if tc.want == "" && got != nil {
				t.Fatalf("PruneHomeCommand = %q, want none", join(got...))
			}
			if tc.want != "" && join(got...) != tc.want {
				t.Fatalf("PruneHomeCommand = %q, want %q", join(got...), tc.want)
			}
		})
	}
}
