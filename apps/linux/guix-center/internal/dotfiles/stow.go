// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package dotfiles

import (
	"bytes"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// markersIgnore is the --ignore pattern blue always passes: the marker
// files must never reach home, because several packages carry the same
// marker names.
const markersIgnore = `--ignore=\.stow-(folding|package)$`

// conflictPatterns pull the home side out of stow's conflict messages.
// They cover every message Stow 2.4.1 prints through conflict():
// "cannot stow A over existing target B since …", "existing target is
// stowed to a different package: B => …", "existing target is not owned
// by stow: B", "… over existing non-directory target B", "… over
// existing directory target B". The absolute-symlink message names the
// package side, so it is left to Reasons only.
var conflictPatterns = []*regexp.Regexp{
	regexp.MustCompile(`over existing (?:non-directory |directory )?target (\S+) since`),
	regexp.MustCompile(`over existing (?:non-directory |directory )?target (\S+)$`),
	regexp.MustCompile(`existing target is stowed to a different package: (\S+) =>`),
	regexp.MustCompile(`existing target is not owned by stow: (\S+)`),
}

// conflictHead is how stow announces a conflict block; only when it is
// present is the exit status read as a conflict rather than a failure.
const conflictHead = "would cause conflicts"

func stow(root string, pkg Package, home string) error { return runStow(root, pkg, home, false) }

func unstow(root string, pkg Package, home string) error { return runStow(root, pkg, home, true) }

// runStow builds the stow argv for the package, runs the dry run, refuses
// on conflicts, then runs the real thing. Nothing is written before the
// dry run has passed.
func runStow(root string, pkg Package, home string, remove bool) error {
	binary, err := exec.LookPath("stow")
	if err != nil {
		return fmt.Errorf("%w: PATH 中没有 stow", errs.ErrNotFound)
	}
	dir, name, err := stowLocation(root, pkg)
	if err != nil {
		return err
	}
	if err := wantDir(filepath.Join(dir, name), "stow 包"); err != nil {
		return err
	}
	if err := wantDir(home, "home"); err != nil {
		return err
	}

	argv := stowArgs(dir, name, home, pkg.Folding, remove)

	dry := append([]string{"--no", "--verbose"}, argv...)
	output, err := callStow(binary, dry)
	if err != nil {
		if strings.Contains(output, conflictHead) {
			return conflictError(pkg.Name, home, output)
		}
		return fmt.Errorf("stow 干跑失败: %v\n%s", err, strings.TrimSpace(output))
	}

	output, err = callStow(binary, append([]string{"--verbose"}, argv...))
	if err != nil {
		return fmt.Errorf("stow 失败: %v\n%s", err, strings.TrimSpace(output))
	}
	return nil
}

// stowArgs is the stow command line for one package. stow takes one level
// of package name, so a grouped package is run with the group as --dir.
func stowArgs(dir, name, home string, folding, remove bool) []string {
	argv := []string{markersIgnore}
	if !folding {
		argv = append(argv, "--no-folding")
	}
	argv = append(argv,
		"--dir="+dir,
		"--target="+home,
	)
	if remove {
		argv = append(argv, "--delete")
	}
	return append(argv, name)
}

// stowLocation returns the directory stow runs in and the single level
// package name. The package's absolute path is authoritative; when it is
// empty the name is split against root the way blue's %stow-split-pkg
// does.
func stowLocation(root string, pkg Package) (string, string, error) {
	if pkg.Path != "" {
		return filepath.Dir(pkg.Path), filepath.Base(pkg.Path), nil
	}
	name := pkg.Name
	if name == "" {
		return "", "", fmt.Errorf("%w: 包没有名字", errs.ErrNotFound)
	}
	if i := strings.LastIndex(name, "/"); i >= 0 {
		if root == "" {
			return "", "", fmt.Errorf("%w: 分组包 %s 需要根目录", errs.ErrValidation, name)
		}
		return filepath.Join(root, filepath.FromSlash(name[:i])), name[i+1:], nil
	}
	if root == "" {
		return "", "", fmt.Errorf("%w: 包 %s 需要根目录", errs.ErrValidation, name)
	}
	return root, name, nil
}

// callStow runs one stow invocation with LC_ALL=C and returns its combined
// output so the caller can parse conflicts and quote failures.
func callStow(binary string, args []string) (string, error) {
	cmd := exec.Command(binary, args...)
	cmd.Env = append(os.Environ(), "LC_ALL=C")
	var buf bytes.Buffer
	cmd.Stdout = &buf
	cmd.Stderr = &buf
	err := cmd.Run()
	return buf.String(), err
}

// conflictError turns stow's conflict block into a *ConflictError with the
// home paths in the way.
func conflictError(pkg, home, output string) error {
	paths := map[string]bool{}
	var reasons []string
	for _, line := range strings.Split(output, "\n") {
		line = strings.TrimSpace(line)
		if !strings.HasPrefix(line, "*") {
			continue
		}
		reason := strings.TrimSpace(strings.TrimPrefix(line, "*"))
		reasons = append(reasons, reason)
		for _, re := range conflictPatterns {
			match := re.FindStringSubmatch(reason)
			if match == nil {
				continue
			}
			paths[homePath(home, match[1])] = true
			break
		}
	}
	list := make([]string, 0, len(paths))
	for p := range paths {
		list = append(list, p)
	}
	sort.Strings(list)
	return &ConflictError{Package: pkg, Paths: list, Reasons: reasons}
}

// homePath turns a stow target, which is relative to the target directory,
// into an absolute home path.
func homePath(home, target string) string {
	if filepath.IsAbs(target) {
		return filepath.Clean(target)
	}
	return filepath.Join(home, filepath.FromSlash(target))
}
