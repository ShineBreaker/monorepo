// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package priv

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// Request is what the client asks the helper to run as root. It crosses
// as JSON in a file whose path is the helper's argument, never through
// a shell, and never carries a password.
type Request struct {
	Argv []string `json:"argv"`
	Dir  string   `json:"dir,omitempty"`
	// Env 是额外传给子进程的环境变量。只放行白名单内的名字——任意
	// 环境变量意味着 LD_PRELOAD 之类的提权注入向量。
	Env []string `json:"env,omitempty"`
}

// allowedEnv 是可以穿过特权边界的环境变量。GUIX_CONFIG_ROOT 告诉配置
// 求值时仓库根在哪里（docs/RUNTIME-PATHS.md）。
var allowedEnv = map[string]bool{"GUIX_CONFIG_ROOT": true}

// Validate is the whitelist: the one place that decides what the helper
// will run as root. Everything not matched here is refused with a reason,
// and the helper and the client both call it, so a refused command is
// refused before any password is asked for.
//
// Allowed:
//
//	guix [time-machine -C LOCK --] system reconfigure|build CONFIG [FLAGS] [-L DIR | --load-path=DIR]...
//	guix [time-machine -C LOCK --] system init CONFIG MOUNTPOINT [FLAGS] [-L DIR | --load-path=DIR]...
//	guix [time-machine -C LOCK --] system switch-generation N | roll-back | delete-generations [ARG]
//	guix gc [FLAGS]
//	guix locate --update|-u [--stats]
//	herd -s /var/run/shepherd/socket status|start|stop|restart [SERVICE]
//	nft [-j] list ARGS
//
// The program must be an absolute path that resolves under /gnu/store
// (profiles and ~/.config/guix/current are symlinks into it). guix ships
// bin/guix as one self-contained file at the store root,
// /gnu/store/<hash>-guix-command, and that name stands for guix; every
// other program keeps its file name. File arguments must be existing
// regular files given by absolute path. Options that take Scheme code
// (-e, --expression, --file and the like) are refused. -L DIR and
// --load-path=DIR are accepted by reconfigure, build and init only: each
// DIR must resolve, symlinks followed, inside the configuration
// repository, which is GUIX_CONFIG_ROOT when the request carries it and
// the working directory otherwise (docs/RUNTIME-PATHS.md).
func (r Request) Validate() error {
	for _, kv := range r.Env {
		name, _, _ := strings.Cut(kv, "=")
		if !allowedEnv[name] {
			return fmt.Errorf("环境变量 %s 不在白名单: %w", name, errs.ErrNotWhitelisted)
		}
	}
	return validate(r)
}

var (
	safeName = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9_.+@-]*$`)
	safeWord = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9_.:/,+@%-]*$`)
)

// StoreRoot is where a program must resolve before the whitelist accepts
// it. It is a variable because tests run the whole elevation chain against
// a fabricated store; production never writes it.
var StoreRoot = "/gnu/store/"

// fileRoots are where a file argument may live after symlinks resolve.
var fileRoots = []string{"/gnu/store/", "/home/", "/data/", "/root/", "/tmp/", "/var/", "/mnt/", "/etc/"}

var guixAllowedFlags = map[string]bool{
	"--dry-run": true, "--derivation": true, "--derivations": true,
	"--allow-downgrades": true, "--fallback": true, "--no-kexec": true,
	"--no-substitutes": true, "--no-build": true,
	"--verbosity=0": true, "--verbosity=1": true, "--verbosity=2": true,
	"--verbosity=3": true, "--verbosity=4": true,
	"-d": true, "-n": true,
}

var guixRefused = []string{"-e", "--expression", "-x", "--load", "-l", "-f", "--file", "-m", "--manifest"}

func validate(r Request) error {
	if len(r.Argv) == 0 {
		return errors.New("空命令")
	}
	for _, a := range r.Argv {
		if a == "" || strings.ContainsAny(a, "\x00\n\r") || len(a) > 4096 {
			return errors.New("参数为空或含非法字符")
		}
	}
	if r.Dir != "" {
		if !filepath.IsAbs(r.Dir) {
			return errors.New("工作目录必须是绝对路径")
		}
		if st, err := os.Stat(r.Dir); err != nil || !st.IsDir() {
			return errors.New("工作目录不存在")
		}
	}
	program, err := resolveProgram(r.Argv[0])
	if err != nil {
		return err
	}
	switch programName(program) {
	case "guix":
		return validateGuix(r, r.Argv[1:])
	case "herd":
		return validateHerd(r.Argv[1:])
	case "nft":
		return validateNft(r.Argv[1:])
	}
	return errs.ErrNotWhitelisted
}

// programName is the name the whitelist decides on. guix is one
// self-contained file at the store root whose name carries the store
// hash, so it is guix; a program inside a store item (herd, nft) is its
// file name.
func programName(real string) string {
	base := filepath.Base(real)
	const command = "guix-command"
	if filepath.Dir(real) == filepath.Clean(StoreRoot) && len(base) == 32+1+len(command) && base[32:] == "-"+command {
		return "guix"
	}
	return base
}

// resolveProgram follows symlinks and insists on a store path.
func resolveProgram(p string) (string, error) {
	if !filepath.IsAbs(p) {
		return "", errors.New("程序必须是绝对路径")
	}
	real, err := filepath.EvalSymlinks(p)
	if err != nil {
		return "", errors.New("程序不存在: " + p)
	}
	if !strings.HasPrefix(real, StoreRoot) {
		return "", errors.New("程序不在 " + StoreRoot + " 下: " + p)
	}
	return real, nil
}

func underRoot(real string) bool {
	for _, root := range fileRoots {
		if strings.HasPrefix(real, root) {
			return true
		}
	}
	return false
}

func fileArg(p string) error {
	if !filepath.IsAbs(p) {
		return errors.New("文件参数必须是绝对路径: " + p)
	}
	st, err := os.Stat(p)
	if err != nil || !st.Mode().IsRegular() {
		return errors.New("文件参数不是普通文件: " + p)
	}
	real, err := filepath.EvalSymlinks(p)
	if err != nil || !underRoot(real) {
		return errors.New("文件参数位置异常: " + p)
	}
	return nil
}

// dirArg 校验 what 指出的目录参数：绝对路径、已存在、是目录，返回解析符号
// 链接后的真实路径。
func dirArg(p, what string) (string, error) {
	if !filepath.IsAbs(p) {
		return "", fmt.Errorf("%s 必须是绝对路径: %s: %w", what, p, errs.ErrNotWhitelisted)
	}
	st, err := os.Stat(p)
	if err != nil || !st.IsDir() {
		return "", fmt.Errorf("%s 不存在或不是目录: %s: %w", what, p, errs.ErrNotWhitelisted)
	}
	real, err := filepath.EvalSymlinks(p)
	if err != nil {
		return "", fmt.Errorf("%s 无法解析: %s: %w", what, p, errs.ErrNotWhitelisted)
	}
	return real, nil
}

// splitLoadPaths 把 -L DIR 与 --load-path=DIR 从参数里取出，返回其余参数与
// 目录列表。只有求值配置文件的子命令接受它们。
func splitLoadPaths(args []string) (rest, dirs []string, err error) {
	for i := 0; i < len(args); i++ {
		a := args[i]
		switch {
		case a == "-L" || a == "--load-path":
			if i+1 == len(args) || args[i+1] == "" || strings.HasPrefix(args[i+1], "-") {
				return nil, nil, fmt.Errorf("%s 缺少目录参数: %w", a, errs.ErrNotWhitelisted)
			}
			dirs = append(dirs, args[i+1])
			i++
		case strings.HasPrefix(a, "--load-path="):
			dir := strings.TrimPrefix(a, "--load-path=")
			if dir == "" {
				return nil, nil, fmt.Errorf("--load-path= 缺少目录: %w", errs.ErrNotWhitelisted)
			}
			dirs = append(dirs, dir)
		default:
			rest = append(rest, a)
		}
	}
	return rest, dirs, nil
}

// configRoot 是 -L 目录必须落在其中的配置仓库根：请求带 GUIX_CONFIG_ROOT
// 时用它，否则用工作目录。同名变量出现多次含义不明，拒绝。
func configRoot(r Request) (string, error) {
	root, found := "", false
	for _, kv := range r.Env {
		name, value, _ := strings.Cut(kv, "=")
		if name != "GUIX_CONFIG_ROOT" {
			continue
		}
		if found {
			return "", fmt.Errorf("GUIX_CONFIG_ROOT 重复: %w", errs.ErrNotWhitelisted)
		}
		root, found = value, true
	}
	if !found {
		return r.Dir, nil
	}
	if root == "" {
		return "", fmt.Errorf("GUIX_CONFIG_ROOT 为空: %w", errs.ErrNotWhitelisted)
	}
	if !filepath.IsAbs(root) {
		return "", fmt.Errorf("GUIX_CONFIG_ROOT 必须是绝对路径: %s: %w", root, errs.ErrNotWhitelisted)
	}
	return root, nil
}

// checkLoadPaths 保证每个 -L 目录都落在配置仓库内：两侧都解析符号链接后按
// 整段路径比较，前缀相同的兄弟目录与指向仓库外的符号链接都拒绝。
func checkLoadPaths(r Request, dirs []string) error {
	if len(dirs) == 0 {
		return nil
	}
	root, err := configRoot(r)
	if err != nil {
		return err
	}
	if root == "" {
		return fmt.Errorf("-L 需要仓库根：GUIX_CONFIG_ROOT 与工作目录都未设置: %w", errs.ErrNotWhitelisted)
	}
	realRoot, err := dirArg(root, "仓库根")
	if err != nil {
		return err
	}
	if !underRoot(realRoot) {
		return fmt.Errorf("仓库根位置异常: %s: %w", realRoot, errs.ErrNotWhitelisted)
	}
	for _, dir := range dirs {
		real, err := dirArg(dir, "-L 目录")
		if err != nil {
			return err
		}
		if real != realRoot && !strings.HasPrefix(real, realRoot+string(filepath.Separator)) {
			return fmt.Errorf("-L 目录 %s 不在仓库根 %s 内: %w", dir, realRoot, errs.ErrNotWhitelisted)
		}
	}
	return nil
}

func validateGuix(r Request, args []string) error {
	// Look through time-machine -C LOCK -- to the command it wraps.
	if len(args) > 0 && args[0] == "time-machine" {
		lock := ""
		if len(args) >= 3 && args[1] == "-C" {
			lock, args = args[2], args[3:]
		} else if len(args) >= 2 && strings.HasPrefix(args[1], "--channels=") {
			lock, args = strings.TrimPrefix(args[1], "--channels="), args[2:]
		} else {
			return errors.New("time-machine 只接受 -C/--channels")
		}
		if err := fileArg(lock); err != nil {
			return err
		}
		if len(args) == 0 || args[0] != "--" {
			return errors.New("time-machine 之后必须是 -- 命令")
		}
		args = args[1:]
	}
	if len(args) == 0 {
		return errors.New("guix 缺少子命令")
	}
	for _, a := range args {
		for _, bad := range guixRefused {
			if a == bad || strings.HasPrefix(a, bad+"=") {
				return errors.New("不允许执行代码的选项: " + a)
			}
		}
	}
	switch args[0] {
	case "system":
		if len(args) < 2 {
			return errs.ErrNotWhitelisted
		}
		sub, rest := args[1], args[2:]
		switch sub {
		case "reconfigure", "build":
			plain, dirs, err := splitLoadPaths(rest)
			if err != nil {
				return err
			}
			if err := checkLoadPaths(r, dirs); err != nil {
				return err
			}
			files := 0
			for _, a := range plain {
				if guixAllowedFlags[a] {
					continue
				}
				if strings.HasPrefix(a, "-") {
					return errors.New("不允许的选项: " + a)
				}
				if err := fileArg(a); err != nil {
					return err
				}
				files++
			}
			if files != 1 {
				return errors.New("需要且只能有一个配置文件参数")
			}
		case "init":
			plain, dirs, err := splitLoadPaths(rest)
			if err != nil {
				return err
			}
			if err := checkLoadPaths(r, dirs); err != nil {
				return err
			}
			if len(plain) != 2 {
				return errors.New("init 需要配置文件与挂载点两个参数")
			}
			if err := fileArg(plain[0]); err != nil {
				return err
			}
			if _, err := dirArg(plain[1], "挂载点"); err != nil {
				return err
			}
		case "switch-generation":
			if len(rest) != 1 {
				return errs.ErrNotWhitelisted
			}
			n, err := strconv.Atoi(rest[0])
			if err != nil || n <= 0 || strconv.Itoa(n) != rest[0] {
				return errs.ErrNotWhitelisted
			}
		case "roll-back":
			for _, flag := range rest {
				if !guixAllowedFlags[flag] {
					return errs.ErrNotWhitelisted
				}
			}
		case "delete-generations":
			for _, a := range rest {
				if guixAllowedFlags[a] || safeWord.MatchString(a) {
					continue
				}
				return errors.New("不允许的参数: " + a)
			}
		default:
			return errs.ErrNotWhitelisted
		}
		return nil
	case "gc":
		for _, a := range args[1:] {
			if guixAllowedFlags[a] || a == "-C" || a == "-F" || a == "--collect-garbage" || a == "--free-space" || a == "--list-dead" || a == "--list-live" || a == "--delete-generations" || safeWord.MatchString(a) {
				continue
			}
			return errors.New("不允许的 gc 选项: " + a)
		}
		return nil
	case "locate":
		return validateLocate(args[1:])
	}
	return errs.ErrNotWhitelisted
}

// validateLocate accepts the maintenance action only: rebuilding the
// file name database, optionally printing its statistics. Run as root,
// guix locate --update writes /var/cache/guix/locate/db.sqlite; run by
// the user it writes $XDG_CACHE_HOME/guix/locate/db.sqlite. Searches,
// --database=FILE (the file may not exist yet, so fileArg cannot check
// it) and --clear stay out of the whitelist.
func validateLocate(args []string) error {
	update := false
	for _, a := range args {
		switch a {
		case "--update", "-u":
			update = true
		case "--stats":
		default:
			return errors.New("locate 只接受 --update 与 --stats: " + a)
		}
	}
	if !update {
		return errors.New("locate 只允许重建数据库: 缺少 --update")
	}
	return nil
}

func validateHerd(args []string) error {
	if len(args) < 3 || args[0] != "-s" || args[1] != "/var/run/shepherd/socket" {
		return errors.New("herd 只允许操作系统 socket")
	}
	return ValidateHerdAction(args[2:])
}

// ValidateHerdAction checks the verb and optional service name accepted
// by the service controls. Socket selection belongs to the caller.
func ValidateHerdAction(args []string) error {
	if len(args) == 0 {
		return errs.ErrNotWhitelisted
	}
	switch args[0] {
	case "status", "start", "stop", "restart":
	default:
		return errs.ErrNotWhitelisted
	}
	rest := args[1:]
	if len(rest) > 1 {
		return errors.New("herd 最多一个服务名")
	}
	for _, a := range rest {
		if !safeName.MatchString(a) {
			return errors.New("服务名不合法: " + a)
		}
	}
	return nil
}

func validateNft(args []string) error {
	for i, a := range args {
		switch a {
		case "-j", "--json", "-s", "--stateless":
			continue
		case "list":
			for _, x := range args[i+1:] {
				if !safeWord.MatchString(x) {
					return errors.New("nft 参数不合法: " + x)
				}
			}
			return nil
		default:
			return errors.New("nft 只允许 list")
		}
	}
	return errors.New("nft 缺少 list")
}

// ParseRequest reads the JSON request file.
func ParseRequest(path string) (Request, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return Request{}, err
	}
	var r Request
	if err := json.Unmarshal(data, &r); err != nil {
		return Request{}, err
	}
	return r, nil
}
