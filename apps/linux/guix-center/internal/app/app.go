// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"context"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	osexec "os/exec"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/bundle"
	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/exec"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/priv"
)

// settingsPath is where the user's preferences live.
func settingsPath() string {
	base, err := os.UserConfigDir()
	if err != nil {
		base = "."
	}
	return filepath.Join(base, "guix-center", "settings.json")
}

// New makes an App with its settings loaded and its runners made.
func New() *App {
	a := &App{
		jobs:     map[string]*Job{},
		cancels:  map[string]func(){},
		settings: defaultSettings(),
	}
	a.loadSettings()
	a.runner = &exec.Runner{}
	a.priv = &priv.Client{Mode: priv.Auto}
	if a.settings.Elevation != "" {
		a.priv.Mode = priv.Mode(a.settings.Elevation)
	}
	a.priv.Ask = a.askPassword
	return a
}

func defaultSettings() Settings {
	return Settings{
		Elevation:       "auto",
		KeepGenerations: 20,
		Language:        "zh-CN",
	}
}

func (a *App) loadSettings() {
	data, err := os.ReadFile(settingsPath())
	if err != nil {
		return
	}
	var s Settings
	if json.Unmarshal(data, &s) != nil {
		return
	}
	if s.Elevation == "" {
		s.Elevation = "auto"
	}
	if s.KeepGenerations == 0 {
		s.KeepGenerations = 20
	}
	a.settings = s
}

// Save persists the settings.
func (a *App) Save() error {
	a.mu.Lock()
	s := a.settings
	a.mu.Unlock()
	path := settingsPath()
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	data, err := json.MarshalIndent(s, "", "  ")
	if err != nil {
		return err
	}
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, data, 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

// Repo returns the opened repository, nil before Open.
func (a *App) Repo() *config.Repo {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.repo
}

// Model returns the config model, nil before Open.
func (a *App) Model() *config.Model {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.model
}

//go:embed scaffold/apply.scm
var scaffoldApply []byte

const scaffoldConfig = `;; Guix Center 创建的示例配置。
;; 应用前请核对本机的启动方式、根分区、区域设置和用户。
(use-modules (gnu)
             (gnu system nss))

(operating-system
  (host-name "guix")
  (timezone "Asia/Shanghai")
  (locale "zh_CN.utf8")
  (bootloader (bootloader-configuration
               (bootloader grub-efi-bootloader)
               (targets '("/boot/efi"))))
  (file-systems (cons (file-system
                       (device (file-system-label "root"))
                       (mount-point "/")
                       (type "btrfs"))
                     %base-file-systems))
  (services %base-services))
`

// RepoIsGit reports whether the opened repository is a git repository.
// Snapshots need one; a plain directory edits fine but the history chain
// is dead, so the interface offers InitGit once per session.
func (a *App) RepoIsGit() bool {
	a.mu.Lock()
	repo := a.repo
	a.mu.Unlock()
	if repo == nil {
		return false
	}
	_, err := os.Stat(filepath.Join(repo.Root, ".git"))
	return err == nil
}

// InitGit runs git init in the opened repository, the user-consented
// answer to a non-git directory. No first commit: the snapshot chain
// does not need one and committing belongs to the user. A pre-existing
// repository is a no-op.
func (a *App) InitGit() error {
	a.mu.Lock()
	repo := a.repo
	a.mu.Unlock()
	if repo == nil {
		return errs.ErrNotFound
	}
	cmd := osexec.Command("git", "init")
	cmd.Dir = repo.Root
	if out, err := cmd.CombinedOutput(); err != nil {
		return fmt.Errorf("git init: %s: %w", out, err)
	}
	return nil
}

// CreateRepo 在新目录或空目录写入示例声明和独立部署入口，然后初始化 Git，不提交。
func (a *App) CreateRepo(path string) error {
	abs, err := filepath.Abs(path)
	if err != nil {
		return err
	}
	if info, err := os.Stat(abs); err == nil {
		if !info.IsDir() {
			return fmt.Errorf("%s 已存在且不是目录: %w", abs, errs.ErrValidation)
		}
		entries, err := os.ReadDir(abs)
		if err != nil {
			return err
		}
		if len(entries) > 0 {
			return fmt.Errorf("%s 非空: %w", abs, errs.ErrValidation)
		}
	} else if !os.IsNotExist(err) {
		return err
	} else if err := os.MkdirAll(abs, 0o755); err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(abs, "config.scm"), []byte(scaffoldConfig), 0o644); err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(abs, "apply.scm"), scaffoldApply, 0o755); err != nil {
		return err
	}
	cmd := osexec.Command("git", "init")
	cmd.Dir = abs
	if out, err := cmd.CombinedOutput(); err != nil {
		return fmt.Errorf("git init: %s: %w", out, err)
	}
	return a.Open(abs)
}

func (a *App) Open(path string) error {
	a.RefreshSnapshot()
	// 索引构建在 repo 赋值之后启动：内核枚举要读仓库的锁。
	if path == "" {
		a.mu.Lock()
		path = a.settings.RepoPath
		a.mu.Unlock()
	}
	if path == "" {
		return errs.ErrNotFound
	}
	repo, err := config.Open(path)
	if err != nil {
		a.emit(Event{Kind: Conflict, Err: err})
		return err
	}
	model, err := config.Load(repo)
	if err != nil {
		a.emit(Event{Kind: Conflict, Err: err})
		return err
	}
	a.mu.Lock()
	a.repo, a.model = repo, model
	a.settings.RepoPath = repo.Root
	a.mu.Unlock()
	a.RefreshPending()
	a.GitStatus()
	a.RefreshIndexes()
	a.RefreshPlugins()
	return nil
}

// rereadAll 全量重建模型并原子替换：发布后不再被修改的模型才能被
// pendingNow 等 goroutine 无锁地并发读取。
func (a *App) rereadAll() {
	a.mu.Lock()
	repo := a.repo
	a.mu.Unlock()
	if repo == nil {
		return
	}
	model, err := config.Load(repo)
	if err != nil {
		a.emit(Event{Kind: ModelLoaded, Err: err})
		return
	}
	a.mu.Lock()
	a.model = model
	a.mu.Unlock()
	a.emit(Event{Kind: ModelLoaded})
}

// apply writes the changes to the disk at once, snapshots the repository's
// managed files onto the history chain, and rereads the model. Editing is
// writing: there is no staging, the history chain is the undo journal.
// A write failure leaves the disk untouched (config.Write is atomic per
// file) and nothing is snapshotted.
func (a *App) apply(changes []config.Change, err error) error {
	if err != nil {
		return err
	}
	if len(changes) == 0 {
		return nil
	}
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	expected := map[string][32]byte{}
	for path, f := range m.Files {
		expected[path] = f.SHA256
	}
	files := snapshotFilesOf(m, changes)
	a.ensureBaseline(m, files)
	if err := config.Write(m.Repo, changes, expected); err != nil {
		if errors.Is(err, errs.ErrChangedExternally) {
			a.rereadAll()
			a.emit(Event{Kind: Conflict, Err: err})
		}
		return err
	}
	a.snapshotAfterWrite(m, files, changes)
	a.rereadAll()
	a.RefreshPending()
	return nil
}

// snapshotFilesOf 是一次写入后要快照的文件集合：模型管理的全部文件
// 加上改动新引入的文件，排序去重。
func snapshotFilesOf(m *config.Model, changes []config.Change) []string {
	files := make([]string, 0, len(m.Files)+len(changes))
	seen := map[string]bool{}
	for path := range m.Files {
		if !seen[path] {
			seen[path] = true
			files = append(files, path)
		}
	}
	for _, ch := range changes {
		if !seen[ch.File] {
			seen[ch.File] = true
			files = append(files, ch.File)
		}
	}
	sort.Strings(files)
	return files
}

// ensureBaseline 在写入前把不在链上的工作区状态补进快照链：首个编辑
// 留住仓库的最初状态，外部改动留住它自己，undo 由此能走回任意一个点。
// 失败降级为 issue，不挡写入——写入本身的原子性不依赖快照。
func (a *App) ensureBaseline(m *config.Model, files []string) {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}
	summary := "外部改动"
	if g.HistoryTip(ctx) == "" {
		summary = "初始状态"
	}
	if _, err := g.EnsureBaseline(ctx, files, summary); err != nil {
		a.emit(Event{Kind: ModelLoaded, Err: fmt.Errorf("基线快照失败（编辑继续）: %w", err)})
	}
}

// snapshotAfterWrite appends the post-write state to the history chain.
// Snapshot failures degrade to an issue event, never block the write that
// already happened.
func (a *App) snapshotAfterWrite(m *config.Model, files []string, changes []config.Change) {
	summary := changeSummary(changes)
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}
	if _, err := g.Snapshot(ctx, files, summary); err != nil {
		a.emit(Event{Kind: ModelLoaded, Err: fmt.Errorf("历史快照失败（编辑已写入）: %w", err)})
	}
}

// changeSummary 把一次写入的改动折成一行快照信息。
func changeSummary(changes []config.Change) string {
	if len(changes) == 1 && changes[0].Summary != "" {
		return changes[0].Summary
	}
	for _, ch := range changes {
		if ch.Summary != "" {
			return fmt.Sprintf("%s 等 %d 项", ch.Summary, len(changes))
		}
	}
	return fmt.Sprintf("%d 项改动", len(changes))
}

func (a *App) AddPackage(collID, spec string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.AddPackage(collID, spec))
}

func (a *App) AddService(collID, module, name string, needsConfig bool) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.AddService(collID, module, name, needsConfig))
}

func (a *App) AddChannel(snippet string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.AddChannel(snippet))
}

func (a *App) RemoveItem(collID string, i int) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.RemoveItem(collID, i))
}

// RemoveModifyDelete 移除 modify-services 的一条删除子句：类型回到隐式基准。
func (a *App) RemoveModifyDelete(collID string, clause int) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.RemoveModifyDelete(collID, clause))
}

func (a *App) SetToggle(id string, on bool) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetToggle(id, on))
}

func (a *App) SetField(id, value string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetField(id, value))
}

// AddString 向字符串集合或副本集合的实例清单追加一项。
func (a *App) AddString(collID, item string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.AddString(collID, item))
}

// SetReplicaField 编辑循环生成集合的模板字段（作用于全部实例）。
func (a *App) SetReplicaField(collID, configType, field, value string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetReplicaField(collID, configType, field, value))
}

// SetServiceField edits one field of one service entry, inserting the
// field or creating the configuration record when it is not there yet.
func (a *App) SetServiceField(collID string, index int, configType, field, value string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetServiceField(collID, index, configType, field, value))
}

// ListInsert 向 append 形状字段的锚定列表插入一个条目（Scheme 原文）。
func (a *App) ListInsert(fieldID string, anchor int, item string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.ListInsert(fieldID, anchor, item))
}

// ListSet 改写锚定列表一项的原文（Scheme 形式）。
func (a *App) ListSet(fieldID string, anchor, item int, text string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.ListSet(fieldID, anchor, item, text))
}

// CollectionSetItem 改写字符串/软件包集合的一项。
func (a *App) CollectionSetItem(collID string, i int, text string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.CollectionSetItem(collID, i, text))
}

// CollectionMoveItem 调整字符串/软件包集合内一项的顺序。
func (a *App) CollectionMoveItem(collID string, i, to int) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.CollectionMoveItem(collID, i, to))
}

// ListMove 把锚定列表的一项移到目标位置。
func (a *App) ListMove(fieldID string, anchor, item, to int) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.ListMove(fieldID, anchor, item, to))
}

// ListRemove 删除锚定列表的一项。
func (a *App) ListRemove(fieldID string, anchor, item int) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.ListRemove(fieldID, anchor, item))
}

// SetCollectionDoc 把集合 define 上方的文档注释改写成标题与正文两行；
// 两者都空时整块删除。
func (a *App) SetCollectionDoc(collID, title, body string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetCollectionDoc(collID, title, body))
}

func (a *App) SetPair(collID string, i int, k, v string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetPair(collID, i, k, v))
}

// SetServiceConfigPair 修改列表形服务配置里的一对的值（键不动时传空 key）。
func (a *App) SetServiceConfigPair(collID string, index, pair int, key, value string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetServiceConfigPair(collID, index, pair, key, value))
}

// RegisterCollections 把未注册集合登记进目标说明书。
func (a *App) RegisterCollections(regs []config.Registration) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.RegisterCollections(regs))
}

// AddServiceConfigPair 在文件映射配置末尾追加最小映射对，RemoveServiceConfigPair
// 移除一对，ReplaceServiceConfigPairValue 用恰好一个 form 的源码替换一对的值。
func (a *App) AddServiceConfigPair(collID string, index int) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.AddServiceConfigPair(collID, index))
}

func (a *App) RemoveServiceConfigPair(collID string, index, pair int) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.RemoveServiceConfigPair(collID, index, pair))
}

func (a *App) ReplaceServiceConfigPairValue(collID string, index, pair int, text string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.ReplaceServiceConfigPairValue(collID, index, pair, text))
}

// SetServiceConfigString 修改字符串列表形服务配置里的一项。
func (a *App) SetServiceConfigString(collID string, index, item int, value string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetServiceConfigString(collID, index, item, value))
}

// SetForkexecArg 修改 forkexec start 的一个字符串启动参数。
func (a *App) SetForkexecArg(fieldID string, index int, value string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetForkexecArg(fieldID, index, value))
}

// MoveServices 把服务条目移动到目标领域 define。
func (a *App) MoveServices(items []config.ServiceRef, targetFile, targetDefine string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	changes, err := m.MoveServices(items, targetFile, targetDefine)
	if err != nil {
		return err
	}
	return a.apply(changes, nil)
}

// RenameDefine renames a top-level define and every resolved reference
// across the repository, including descriptor files. The rename writes
// and snapshots through the same path as every edit. The report names
// the files skipped as unreadable or malformed.
func (a *App) RenameDefine(file, oldName, newName string) (config.RenameReport, error) {
	m := a.Model()
	if m == nil {
		return config.RenameReport{}, errs.ErrNotFound
	}
	report, err := m.RenameDefineReport(file, oldName, newName)
	if err != nil {
		return config.RenameReport{}, err
	}
	if len(report.Changes) == 0 {
		return report, nil
	}
	if err := a.apply(report.Changes, nil); err != nil {
		return config.RenameReport{}, err
	}
	return report, nil
}

// ReplaceSnippet 用编辑后的整段 define 替换集合的源码；校验在 config 层。
func (a *App) ReplaceSnippet(collID, text string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.ReplaceSnippet(collID, text))
}

// FormatDefine 格式化集合的 define（含文档注释块），只重写该 define 的字节区间。
func (a *App) FormatDefine(collID string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.FormatDefine(collID))
}

// FormatFiles 格式化全部受管文件，返回跳过的文件名。
// 这是维护页「格式化所有文件」的唯一文件级入口。
func (a *App) FormatFiles() ([]string, error) {
	m := a.Model()
	if m == nil {
		return nil, errs.ErrNotFound
	}
	changes, skipped, err := m.FormatFiles()
	if err != nil {
		return skipped, err
	}
	return skipped, a.apply(changes, nil)
}

// ReplaceSnippetRenaming 用编辑后的 define 替换集合源码；片段里的 define
// 名与原名不同时先经 RenameDefine 改名并同步重写所有引用，再替换 define
// 本体，两步各入历史。调用方负责在改名前向用户确认——改名会跨文件重写
// 引用，不是单点编辑。新名冲突或非法时 rename 的校验在 config 层失败关闭，
// 写入不发生。
func (a *App) ReplaceSnippetRenaming(collID, text string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	col, err := m.Collection(collID)
	if err != nil {
		return err
	}
	newName, err := config.SnippetDefineName(text)
	if err != nil {
		return err
	}
	if newName != col.Define {
		if err := a.apply(m.RenameDefine(col.File, col.Define, newName)); err != nil {
			return err
		}
		m = a.Model()
		if m == nil {
			return errs.ErrNotFound
		}
		collID = col.File + "#" + newName
	}
	return a.apply(m.ReplaceSnippet(collID, text))
}

// ReplaceFieldSnippet 替换一个字段的值区间；校验在 config 层。
func (a *App) ReplaceFieldSnippet(fieldID, text string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.ReplaceFieldSnippet(fieldID, text))
}

// AddFileSystem 向 file-systems 集合插入骨架记录。
func (a *App) AddFileSystem(collID string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.AddFileSystem(collID))
}

// AddForkexecArg 在 forkexec start 的 argv 末尾添加一个字符串参数。
func (a *App) AddForkexecArg(fieldID, value string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.AddForkexecArg(fieldID, value))
}

// RemoveForkexecArg 移除 forkexec start 的一个参数。
func (a *App) RemoveForkexecArg(fieldID string, index int) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.RemoveForkexecArg(fieldID, index))
}

// Landing returns the landing choice for an addition.
func (a *App) Landing(kind config.Kind, module string) (config.Landing, error) {
	m := a.Model()
	if m == nil {
		return config.Landing{}, errs.ErrNotFound
	}
	return m.SuggestLanding(kind, module)
}

// CreateCollection makes a new collection and stages the new file and
// the entry's new reference.
func (a *App) CreateCollection(layer config.Layer, kind config.Kind, channel, category, title, module string) (string, error) {
	m := a.Model()
	if m == nil {
		return "", errs.ErrNotFound
	}
	changes, id, err := m.CreateCollection(layer, kind, channel, category, title, module)
	if err != nil {
		return "", err
	}
	return id, a.apply(changes, nil)
}

// Search queries the online directory; the result arrives as a
// CatalogReady event.
func (a *App) Search(ctx context.Context, kind config.Kind, query string, page int) error {
	a.mu.Lock()
	client := a.catalog
	a.mu.Unlock()
	if client == nil {
		client = catalog.New(catalog.DefaultBase, &catalog.Cache{Dir: catalogCacheDir()}, 0)
		a.mu.Lock()
		a.catalog = client
		a.mu.Unlock()
	}
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	var err error
	switch kind {
	case config.Services:
		a.lastServices, err = client.SearchServices(ctx, query, page, 20)
	case config.Channels:
		a.lastChannels, err = client.SearchChannels(ctx, query, page, 20)
	default:
		a.lastPackages, err = client.SearchPackages(ctx, query, page, 20)
	}
	a.emit(Event{Kind: CatalogReady, Err: err})
	return err
}

func catalogCacheDir() string {
	base, err := os.UserCacheDir()
	if err != nil {
		return ""
	}
	return filepath.Join(base, "guix-center", "catalog")
}

// RefreshSnapshot collects the live state on a goroutine.
func (a *App) RefreshSnapshot() {
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		snap := guixstate.Collect(ctx, guixstate.Options{})
		a.mu.Lock()
		a.snapshot = snap
		a.mu.Unlock()
		a.emit(Event{Kind: SnapshotReady})
	}()
}

// Snapshot is the last collected state, nil before the first.
func (a *App) Snapshot() *guixstate.Snapshot {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.snapshot
}

// RefreshPending bundles the entry and diffs it against the current
// generation on a goroutine.
func (a *App) RefreshPending() {
	a.wg.Add(1)
	go func() {
		defer a.wg.Done()
		pending, err := a.pendingNow(context.Background())
		a.mu.Lock()
		a.pending = pending
		a.mu.Unlock()
		a.emit(Event{Kind: PendingReady, Err: err})
	}()
}

// WaitIdle 等后台任务（写仓库 tmp/ 的 bundle 展开等）全部结束。
// 测试在拆 TempDir 前调用；窗口关闭时同样应调用。
func (a *App) WaitIdle() {
	a.wg.Wait()
}

func (a *App) pendingNow(ctx context.Context) (deploy.Pending, error) {
	m := a.Model()
	snap := a.Snapshot()
	if m == nil {
		return deploy.Pending{}, errs.ErrNotFound
	}
	result, err := bundleExpand(m.Repo)
	if err != nil {
		return deploy.Pending{}, err
	}
	current, homeCurrent := "", ""
	if snap != nil {
		current, homeCurrent = snap.SystemConfig, snap.HomeConfig
	}
	return deploy.PendingOf(result, current, "", homeCurrent)
}

// Pending is the last computed pending diff.
func (a *App) Pending() deploy.Pending {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.pending
}

// Plan is the pipeline plan for the repository and the settings.
func (a *App) Plan() deploy.Plan {
	a.mu.Lock()
	repo, s := a.repo, a.settings
	a.mu.Unlock()
	plan := deploy.Plan{
		Guix:            guixstate.GuixPath(),
		KeepGenerations: s.KeepGenerations,
		SystemFlags:     strings.Fields(s.SystemFlags),
		Post:            s.PostActions,
	}
	if repo != nil {
		plan.Dir = repo.Root
		if repo.Lock != "" {
			plan.Lock = repo.Abs(repo.Lock)
		}
		// 部署用原始入口：load 链与 include/local-file 的词法路径
		// 在仓库原地解析才正确；bundle 展开只服务于 pending diff。
		plan.Entry = repo.Abs(repo.Entry)
		plan.HomeEntry = ""
		if repo.HomeEntry != "" {
			plan.HomeEntry = repo.Abs(repo.HomeEntry)
		}
	}
	return plan
}

// Jobs lists the jobs of this session, newest first.
func (a *App) Jobs() []*Job {
	a.mu.Lock()
	defer a.mu.Unlock()
	out := make([]*Job, 0, len(a.jobs))
	for _, j := range a.jobs {
		out = append(out, j)
	}
	return out
}

// Cancel interrupts a job.
func (a *App) Cancel(id string) {
	a.mu.Lock()
	cancel := a.cancels[id]
	a.mu.Unlock()
	if cancel != nil {
		cancel()
	}
}

// emit hands an event to the window from any goroutine.
func (a *App) emit(e Event) {
	a.mu.Lock()
	notify := a.Notify
	a.mu.Unlock()
	if notify != nil {
		notify(e)
	}
}

// EmitSnapshotReady posts a SnapshotReady event for a UI-level state
// change outside the app layer itself: the icon cache filling in is the
// one current use. It exists so the GUI does not reach into emit, which
// is otherwise the app layer's own plumbing.
func (a *App) EmitSnapshotReady() {
	a.emit(Event{Kind: SnapshotReady})
}

// ItemDoc is the documentation block above one entry of a collection.
func (a *App) ItemDoc(collID string, index int) string {
	m := a.Model()
	if m == nil {
		return ""
	}
	return m.ItemDoc(collID, index)
}

// SetItemDoc rewrites the comment block above one entry.
func (a *App) SetItemDoc(collID string, index int, lines []string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.apply(m.SetItemDoc(collID, index, lines))
}

// bundleExpandPath is where the expanded entry goes for a repository.
func bundleExpandPath(repo *config.Repo) string {
	dest := bundle.DefaultDestination(repo.Abs(repo.Entry))
	return filepath.Join(dest.Dir, dest.Name)
}

// bundleExpand expands the entry and writes it to its destination,
// returning the path of the written file.
func bundleExpand(repo *config.Repo) (string, error) {
	dest := bundle.DefaultDestination(repo.Abs(repo.Entry))
	result, err := bundle.Expand(bundle.Options{Entry: repo.Abs(repo.Entry)})
	if err != nil {
		return "", err
	}
	return bundle.Write(dest.Dir, dest.Name, result.Bytes)
}

// Settings returns a copy of the settings.
func (a *App) Settings() Settings {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.settings
}

// SetSettings replaces the settings and saves them.
func (a *App) SetSettings(s Settings) error {
	a.mu.Lock()
	a.settings = s
	if a.priv != nil {
		a.priv.Mode = priv.Mode(s.Elevation)
		if a.priv.Mode == "" {
			a.priv.Mode = priv.Auto
		}
	}
	a.mu.Unlock()
	return a.Save()
}

// GitStatusEntries is the last git status.
func (a *App) GitStatusEntries() []deploy.GitStatusEntry {
	a.mu.Lock()
	defer a.mu.Unlock()
	return append([]deploy.GitStatusEntry(nil), a.gitStatus...)
}

// GitBranch is the repository's current branch, "" when unknown.
func (a *App) GitBranch() string {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.branch
}

// LastPackages, LastServices and LastChannels are the last search pages.
func (a *App) LastPackages() catalog.Page[catalog.Package] {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.lastPackages
}
func (a *App) LastServices() catalog.Page[catalog.Service] {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.lastServices
}
func (a *App) LastChannels() catalog.Page[catalog.Channel] {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.lastChannels
}

// PasswordRequest is a pending password dialog of the privilege
// fallback; the interface shows it, collects the password and calls
// AnswerPassword once.
type PasswordRequest struct {
	Argv   []string
	Reason string
	reply  chan<- string
	done   bool
}

// passwordReq is what the interface reads; nil when nothing is asked.
func (a *App) passwordReq() *PasswordRequest {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.passwordReqState
}

// PasswordRequest exposes the pending request to the interface.
func (a *App) PasswordRequest() (argv []string, reason string, pending bool) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.passwordReqState == nil {
		return nil, "", false
	}
	return a.passwordReqState.Argv, a.passwordReqState.Reason, true
}

// AnswerPassword hands the dialog's result back: the password, or ""
// when the user cancelled.
func (a *App) AnswerPassword(password string) {
	a.mu.Lock()
	req := a.passwordReqState
	a.passwordReqState = nil
	a.mu.Unlock()
	if req != nil {
		req.reply <- password
	}
}

// askPassword is the priv client's Ask: it parks the privileged job's
// goroutine until the interface answers.
func (a *App) askPassword(prompt priv.Prompt) (string, error) {
	reply := make(chan string, 1)
	a.mu.Lock()
	a.passwordReqState = &PasswordRequest{Argv: prompt.Argv, Reason: prompt.Reason, reply: reply}
	a.mu.Unlock()
	a.emit(Event{Kind: PasswordNeeded})
	password := <-reply
	if password == "" {
		return "", errs.ErrElevationDenied
	}
	return password, nil
}
