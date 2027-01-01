// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"crypto/sha256"
	_ "embed"
	"encoding/hex"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"slices"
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
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// New makes an App with its settings loaded and its runners made.
func New() *App {
	a := &App{
		cancels:  map[string]func(){},
		catalog:  catalog.New("", &catalog.Cache{}, 0),
		settings: defaultSettings(),
		JobEnv:   ambientJobEnv(os.Environ()),
	}
	a.loadSettings()
	a.runner = &exec.Runner{}
	a.priv = &priv.Client{Mode: priv.Auto}
	if a.settings.Elevation != "" {
		a.priv.Mode = priv.Mode(a.settings.Elevation)
	}
	a.priv.Ask = a.askPassword
	// 在线目录的重试预算与部署同源，读取时拿最新的设置值，
	// 设置一改即生效，不用重建客户端。
	a.catalog.SetRetries(func() int { return a.Settings().NetworkRetries }, nil)
	// 在线目录与子进程共享设置页的代理地址；读取时取最新设置，留空
	// 回退 http.ProxyFromEnvironment。
	a.catalog.SetProxy(func() (*url.URL, error) {
		return parseProxyURL(a.Settings().Proxy)
	})
	return a
}

// SetElevation overrides how privilege is obtained for this App instance,
// regardless of the saved setting. The CLI calls it with priv.Password so
// privileged commands go through sudo in the terminal; the GUI leaves the
// saved setting in charge.
func (a *App) SetElevation(mode priv.Mode) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.priv != nil {
		a.priv.Mode = mode
	}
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
	defer a.mu.Unlock()
	return a.repo != nil && a.isGit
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
	if err := (deploy.Git{Dir: repo.Root}).Init(context.Background()); err != nil {
		return err
	}
	a.mu.Lock()
	if a.repo != nil && a.repo.Root == repo.Root {
		a.isGit = true
	}
	a.mu.Unlock()
	a.emit(Event{Kind: ModelLoaded})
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
	if err := (deploy.Git{Dir: abs}).Init(context.Background()); err != nil {
		return err
	}
	return a.Open(abs)
}

func (a *App) Open(path string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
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
	model, err := loadRepository(path)
	if err != nil {
		a.emit(Event{Kind: Conflict, Err: err})
		return err
	}
	a.publish(model)
	a.RefreshFiles()
	a.RefreshPending()
	a.GitStatus()
	a.RefreshIndexes()
	a.RefreshPlugins()
	return nil
}

// publish 把加载好的模型换进 App：各刷新的版本号一起前进，此前
// 启动的后台刷新拿到旧版本号，结果不再发布。
func (a *App) publish(model *config.Model) {
	repo := model.Repo
	gitOK := isGitRepo(repo.Root)
	a.snapshotCacheMu.Lock()
	a.snapshotCache.Reset()
	a.snapshotCacheMu.Unlock()
	a.mu.Lock()
	a.cancelRefreshesLocked()
	a.repo, a.model = repo, model
	a.isGit = gitOK
	a.lastUndoHash = ""
	a.gitRevision++
	a.filesRevision++
	a.pendingRevision++
	a.deployMarkEpoch++
	a.filePaths = nil
	a.repoFilePaths = nil
	a.indexRevision++
	a.pluginRevision++
	a.gitStatus, a.branch = nil, ""
	a.indexes, a.kernels, a.firmwares = nil, nil, nil
	a.plugins, a.pluginStates = nil, nil
	a.pending = deploy.Pending{}
	a.pendingSem = PendingSem{}
	a.baselineCaches = nil
	a.settings.RepoPath = repo.Root
	a.mu.Unlock()
	a.emit(Event{Kind: ModelLoaded})
}

func (a *App) cancelRefreshesLocked() {
	if a.pendingCancel != nil {
		a.pendingCancel()
		a.pendingCancel = nil
	}
	if a.gitCancel != nil {
		a.gitCancel()
		a.gitCancel = nil
	}
	if a.filesCancel != nil {
		a.filesCancel()
		a.filesCancel = nil
	}
}

// withoutWindow 报告仓库是否以没有窗口的方式打开：写入之后的后台
// 刷新（文件清单、待应用差异、Git 状态）没有界面可通知，全部跳过。
func (a *App) withoutWindow() bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.headless
}

func loadRepository(path string) (*config.Model, error) {
	repo, err := config.Open(path)
	if err != nil {
		return nil, err
	}
	return config.Load(repo)
}

func loadRepositoryWithHost(root, host string, prev, preloaded map[string]*config.File) (*config.Model, error) {
	repo, err := config.OpenWithHost(root, host)
	if err != nil {
		return nil, err
	}
	return config.LoadWithCache(repo, prev, preloaded)
}

// rereadAll reloads the model incrementally (preserving ActiveHost) and
// atomically replaces a.model so concurrent readers see an immutable snapshot.
func (a *App) rereadAll() {
	a.rereadAllCached(nil, true)
}

func (a *App) rereadAllCached(preloaded map[string]*config.File, refreshFiles bool) {
	a.mu.Lock()
	repo := a.repo
	prevModel := a.model
	a.mu.Unlock()
	if repo == nil {
		return
	}
	var prevFiles map[string]*config.File
	if prevModel != nil {
		prevFiles = prevModel.Files
	}
	model, err := loadRepositoryWithHost(repo.Root, repo.ActiveHost, prevFiles, preloaded)
	if err != nil {
		a.emit(Event{Kind: ModelLoaded, Err: err})
		return
	}
	a.mu.Lock()
	a.repo, a.model = model.Repo, model
	undoHash := a.lastUndoHash
	a.mu.Unlock()
	if refreshFiles {
		a.RefreshFiles()
	}
	a.emit(Event{Kind: ModelLoaded, UndoHash: undoHash})
}

// LastWriteUndoHash returns the pre-edit snapshot hash recorded atomically by
// the most recent writeChanges call.
func (a *App) LastWriteUndoHash() string {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.lastUndoHash
}

// edit keeps planning, writing, snapshotting and reloading in one transaction.
func (a *App) edit(plan func(*config.Model) ([]config.Change, error)) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	changes, err := plan(m)
	if err != nil {
		return err
	}
	return a.writeChanges(m, changes)
}

// writeChanges writes the changes to the disk at once, snapshots the repository's
// managed files onto the history chain, and rereads the model incrementally.
// The caller holds repoMu.
func (a *App) writeChanges(m *config.Model, changes []config.Change) error {
	if len(changes) == 0 {
		return nil
	}
	expected := map[string][32]byte{}
	for p, f := range m.Files {
		expected[p] = f.SHA256
	}
	files := snapshotFilesOf(m, changes)
	known := knownFilesOf(m, nil)
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}
	beforeTip := g.HistoryTipFast(ctx)
	baselineHash := a.ensureBaselineCached(m, files, known)
	preloaded, err := config.WriteFiles(m.Repo, changes, expected)
	if err != nil {
		if errors.Is(err, errs.ErrChangedExternally) {
			a.rereadAllCached(nil, false)
			a.emit(Event{Kind: Conflict, Err: err})
		}
		return err
	}
	postKnown := knownFilesOf(m, preloaded)
	a.snapshotAfterWriteCached(m, files, postKnown, changeSummary(changes))
	undoHash := beforeTip
	if baselineHash != "" {
		undoHash = baselineHash
	}
	a.mu.Lock()
	a.lastUndoHash = undoHash
	a.mu.Unlock()
	refreshFiles := false
	for _, ch := range changes {
		if ch.Old == nil || ch.New == nil || m.Files[ch.File] == nil {
			refreshFiles = true
			break
		}
	}
	a.rereadAllCached(preloaded, refreshFiles)
	a.RefreshPending()
	a.GitStatus()
	return nil
}

func knownFilesOf(m *config.Model, updates map[string]*config.File) map[string]deploy.KnownFile {
	size := 0
	if m != nil {
		size += len(m.Files)
	}
	size += len(updates)
	if size == 0 {
		return nil
	}
	known := make(map[string]deploy.KnownFile, size)
	if m != nil {
		for p, f := range m.Files {
			if f != nil {
				known[p] = deploy.KnownFile{Data: f.Data, SHA256: f.SHA256, ModTime: f.ModTime}
			}
		}
	}
	for p, f := range updates {
		if f != nil {
			known[p] = deploy.KnownFile{Data: f.Data, SHA256: f.SHA256, ModTime: f.ModTime}
		}
	}
	return known
}

// snapshotFilesOf 是一次写入后要快照的文件集合：模型管理的全部文件
// 加上改动新引入的文件，排序去重。
func snapshotFilesOf(m *config.Model, changes []config.Change) []string {
	files := make([]string, 0, len(m.Files)+len(changes))
	seen := map[string]bool{}
	if lock := m.Repo.Lock; lock != "" {
		files = append(files, lock)
		seen[lock] = true
	}
	for p := range m.Files {
		if !seen[p] {
			seen[p] = true
			files = append(files, p)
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

func (a *App) ensureBaseline(m *config.Model, files []string) {
	a.ensureBaselineCached(m, files, knownFilesOf(m, nil))
}

func (a *App) ensureBaselineCached(m *config.Model, files []string, known map[string]deploy.KnownFile) string {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}
	summary := "外部改动"
	if g.HistoryTipFast(ctx) == "" {
		summary = "初始状态"
	}
	a.snapshotCacheMu.Lock()
	hash, err := g.EnsureBaselineCached(ctx, &a.snapshotCache, files, known, summary)
	a.snapshotCacheMu.Unlock()
	if err != nil {
		a.emit(Event{Kind: ModelLoaded, Err: fmt.Errorf("基线快照失败（编辑继续）: %w", err)})
		return ""
	}
	return hash
}

func (a *App) snapshotAfterWrite(m *config.Model, files []string, summary string) {
	a.snapshotAfterWriteCached(m, files, knownFilesOf(m, nil), summary)
}

func (a *App) snapshotAfterWriteCached(m *config.Model, files []string, known map[string]deploy.KnownFile, summary string) {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}
	a.snapshotCacheMu.Lock()
	_, err := g.SnapshotCached(ctx, &a.snapshotCache, files, known, summary)
	a.snapshotCacheMu.Unlock()
	if err != nil {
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
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddPackage(collID, spec)
	})
}

func (a *App) AddService(collID, module, name string, needsConfig bool) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddService(collID, module, name, needsConfig)
	})
}

func (a *App) AddServiceWithConfigType(collID, module, name, configType string, needsConfig bool) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddServiceWithConfigType(collID, module, name, configType, needsConfig)
	})
}

func (a *App) AddChannel(snippet string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddChannel(snippet)
	})
}

// RemoveChannel deletes a (channel …) declaration from the channels file
// and rebuilds the local channel indexes so searches stop offering its
// packages.
func (a *App) RemoveChannel(name string) error {
	if err := a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.RemoveChannel(name)
	}); err != nil {
		return err
	}
	a.RefreshIndexes()
	return nil
}

func (a *App) RemoveItem(collID string, i int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.RemoveItem(collID, i)
	})
}

// RemoveItems removes multiple collection items in a single atomic transaction
// and a single history snapshot.
func (a *App) RemoveItems(targets []ItemTarget) error {
	if len(targets) == 0 {
		return nil
	}
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	byColl := map[string][]int{}
	for _, t := range targets {
		byColl[t.CollectionID] = append(byColl[t.CollectionID], t.Index)
	}
	// Preserve pre-batch model state and compose edits in memory before writing.
	work := *m
	workFiles := make(map[string]*config.File, len(m.Files))
	for k, v := range m.Files {
		workFiles[k] = v
	}
	work.Files = workFiles
	merged := map[string]config.Change{}
	var order []string
	var err error
	cur := &work
	for collID, indexes := range byColl {
		sort.Sort(sort.Reverse(sort.IntSlice(indexes)))
		for _, idx := range indexes {
			var changes []config.Change
			changes, err = cur.RemoveItem(collID, idx)
			if err != nil {
				return err
			}
			preloaded := map[string]*config.File{}
			for _, ch := range changes {
				if prevCh, exists := merged[ch.File]; exists {
					prevCh.New = ch.New
					prevCh.Summary = ch.Summary
					merged[ch.File] = prevCh
				} else {
					merged[ch.File] = ch
					order = append(order, ch.File)
				}
				if src, parseErr := sexp.Parse(ch.New); parseErr == nil {
					preloaded[ch.File] = &config.File{
						Path:   ch.File,
						Data:   ch.New,
						SHA256: sha256.Sum256(ch.New),
						Size:   int64(len(ch.New)),
						Src:    src,
					}
				}
			}
			cur, err = config.LoadWithCache(m.Repo, cur.Files, preloaded)
			if err != nil {
				return err
			}
		}
	}
	out := make([]config.Change, 0, len(order))
	for _, file := range order {
		out = append(out, merged[file])
	}
	if len(out) > 1 {
		out[0].Summary = fmt.Sprintf("批量移除 %d 项", len(targets))
	}
	return a.writeChanges(m, out)
}

// RemoveModifyDelete 移除 modify-services 的一条删除子句：类型回到隐式基准。
func (a *App) RemoveModifyDelete(collID string, clause int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.RemoveModifyDelete(collID, clause)
	})
}

func (a *App) SetToggle(id string, on bool) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetToggle(id, on)
	})
}

func (a *App) SetField(id, value string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetField(id, value)
	})
}

// AddString 向字符串集合或副本集合的实例清单追加一项。
func (a *App) AddString(collID, item string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddString(collID, item)
	})
}

// SetReplicaField 编辑循环生成集合的模板字段（作用于全部实例）。
func (a *App) SetReplicaField(collID, configType, field, value string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetReplicaField(collID, configType, field, value)
	})
}

// SetServiceField edits one field of one service entry, inserting the
// field or creating the configuration record when it is not there yet.
func (a *App) SetServiceField(collID string, index int, configType, field, value string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetServiceField(collID, index, configType, field, value)
	})
}

// ListInsert 向 append 形状字段的锚定列表插入一个条目（Scheme 原文）。
func (a *App) ListInsert(fieldID string, anchor int, item string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.ListInsert(fieldID, anchor, item)
	})
}

// ListSet 改写锚定列表一项的原文（Scheme 形式）。
func (a *App) ListSet(fieldID string, anchor, item int, text string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.ListSet(fieldID, anchor, item, text)
	})
}

// CollectionSetItem 改写字符串/软件包集合的一项。
func (a *App) CollectionSetItem(collID string, i int, text string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.CollectionSetItem(collID, i, text)
	})
}

// CollectionMoveItem 调整字符串/软件包集合内一项的顺序。
func (a *App) CollectionMoveItem(collID string, i, to int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.CollectionMoveItem(collID, i, to)
	})
}

// ListMove 把锚定列表的一项移到目标位置。
func (a *App) ListMove(fieldID string, anchor, item, to int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.ListMove(fieldID, anchor, item, to)
	})
}

// ListRemove 删除锚定列表的一项。
func (a *App) ListRemove(fieldID string, anchor, item int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.ListRemove(fieldID, anchor, item)
	})
}

// SetCollectionDoc 把集合 define 上方的文档注释改写成标题与正文两行；
// 两者都空时整块删除。
func (a *App) SetCollectionDoc(collID, title, body string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetCollectionDoc(collID, title, body)
	})
}

func (a *App) SetPair(collID string, i int, k, v string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetPair(collID, i, k, v)
	})
}

// SetServiceConfigPair 修改列表形服务配置里的一对的值（键不动时传空 key）。
func (a *App) SetServiceConfigPair(collID string, index, pair int, key, value string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetServiceConfigPair(collID, index, pair, key, value)
	})
}

// RegisterCollections 把未注册集合登记进目标说明书。
func (a *App) RegisterCollections(regs []config.Registration) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.RegisterCollections(regs)
	})
}

// AddServiceConfigPair 在文件映射配置末尾追加最小映射对，RemoveServiceConfigPair
// 移除一对，ReplaceServiceConfigPairValue 用恰好一个 form 的源码替换一对的值。
func (a *App) AddServiceConfigPair(collID string, index int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddServiceConfigPair(collID, index)
	})
}

func (a *App) RemoveServiceConfigPair(collID string, index, pair int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.RemoveServiceConfigPair(collID, index, pair)
	})
}

func (a *App) ReplaceServiceConfigPairValue(collID string, index, pair int, text string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.ReplaceServiceConfigPairValue(collID, index, pair, text)
	})
}

// SetServiceConfigString 修改字符串列表形服务配置里的一项。
func (a *App) SetServiceConfigString(collID string, index, item int, value string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetServiceConfigString(collID, index, item, value)
	})
}

func (a *App) AddServiceConfigString(collID string, index int, value string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddServiceConfigString(collID, index, value)
	})
}

func (a *App) RemoveServiceConfigString(collID string, index, item int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.RemoveServiceConfigString(collID, index, item)
	})
}

func (a *App) ReplaceServiceEntrySnippet(collID string, index int, text string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.ReplaceServiceEntrySnippet(collID, index, text)
	})
}

func (a *App) AddServiceHost(collID string, index int, ip, canonical string, aliases []string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddServiceHost(collID, index, ip, canonical, aliases)
	})
}

func (a *App) RemoveServiceHost(collID string, index, hostIndex int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.RemoveServiceHost(collID, index, hostIndex)
	})
}

func (a *App) AddGuixSubstituteURL(collID string, index int, url string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddGuixSubstituteURL(collID, index, url)
	})
}

func (a *App) RemoveGuixSubstituteURL(collID string, index, urlIndex int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.RemoveGuixSubstituteURL(collID, index, urlIndex)
	})
}

func (a *App) SetSpecialFilePath(collID string, index int, path string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetSpecialFilePath(collID, index, path)
	})
}

func (a *App) ReplaceLocalBinding(file string, start, end int, text string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.ReplaceLocalBinding(file, start, end, text)
	})
}

func (a *App) SetPlainFileContent(file string, nodeStart, nodeEnd int, content string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetPlainFileContent(file, nodeStart, nodeEnd, content)
	})
}

func (a *App) AddShepherdServiceRecord(collID string, index int, provision string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddShepherdServiceRecord(collID, index, provision)
	})
}

func (a *App) EnsureFileModules(file string, modules []string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.EnsureFileModules(file, modules)
	})
}

// PlanSimpleService previews a scenario-based complex service template without
// modifying disk.
func (a *App) PlanSimpleService(collID string, spec config.SimpleServiceSpec) (config.SimpleServicePlan, error) {
	m := a.Model()
	if m == nil {
		return config.SimpleServicePlan{}, errs.ErrNotFound
	}
	return m.PlanSimpleService(collID, spec)
}

// ApplySimpleService writes any companion scaffold files (preserving +x and
// snapshotting) and applies the generated Scheme changes, returning the first
// created scaffold file path (empty when none was created).
func (a *App) ApplySimpleService(collID string, spec config.SimpleServiceSpec) (string, error) {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	m := a.Model()
	if m == nil {
		return "", errs.ErrNotFound
	}
	plan, err := m.PlanSimpleService(collID, spec)
	if err != nil {
		return "", err
	}
	created := ""
	for _, f := range plan.Files {
		if err := a.writeRepoFileLocked(f.Path, f.Data, [32]byte{}, WriteFileOptions{
			Create:     true,
			Executable: f.Executable,
			Summary:    "新建配套文件 " + f.Path,
		}); err != nil {
			return "", err
		}
		if created == "" {
			created = f.Path
		}
	}
	cur := a.Model()
	if cur == nil {
		return created, errs.ErrNotFound
	}
	fresh, err := cur.PlanSimpleService(collID, spec)
	if err != nil {
		return created, err
	}
	if err := a.writeChanges(cur, fresh.Changes); err != nil {
		return created, err
	}
	return created, nil
}

// SetForkexecArg 修改 forkexec start 的一个字符串启动参数。
func (a *App) SetForkexecArg(fieldID string, index int, value string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetForkexecArg(fieldID, index, value)
	})
}

// MoveServices 把服务条目移动到目标领域 define。
func (a *App) MoveServices(items []config.ServiceRef, targetFile, targetDefine string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.MoveServices(items, targetFile, targetDefine)
	})
}

// RenameDefine renames a top-level define and every resolved reference
// across the repository, including descriptor files. The rename writes
// and snapshots through the same path as every edit. The report names
// the files skipped as unreadable or malformed.
func (a *App) RenameDefine(file, oldName, newName string) (config.RenameReport, error) {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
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
	if err := a.writeChanges(m, report.Changes); err != nil {
		return config.RenameReport{}, err
	}
	return report, nil
}

// ReplaceSnippet 用编辑后的整段 define 替换集合的源码；校验在 config 层。
func (a *App) ReplaceSnippet(collID, text string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.ReplaceSnippet(collID, text)
	})
}

// FormatDefine 格式化集合的 define（含文档注释块），只重写该 define 的字节区间。
func (a *App) FormatDefine(collID string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.FormatDefine(collID)
	})
}

// FormatFiles 格式化全部受管文件，返回跳过的文件名。
// 这是维护页「格式化所有文件」的唯一文件级入口。
func (a *App) FormatFiles() ([]string, error) {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	m := a.Model()
	if m == nil {
		return nil, errs.ErrNotFound
	}
	changes, skipped, err := m.FormatFiles()
	if err != nil {
		return skipped, err
	}
	return skipped, a.writeChanges(m, changes)
}

// ReplaceSnippetRenaming 用编辑后的 define 替换集合源码；片段里的 define
// 名与原名不同时先经 RenameDefine 改名并同步重写所有引用，再替换 define
// 本体，两步各入历史。collID 是集合 id 或「文件#define」（包变量、辅助
// 函数、%system 这类非集合），两者走同一套流程。调用方负责在改名前向用户
// 确认：改名会跨文件重写引用，不是单点编辑。新名冲突或非法时 rename 的
// 校验在 config 层失败关闭，写入不发生。
func (a *App) ReplaceSnippetRenaming(collID, text string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	loc, ok := m.LocateCollection(collID)
	if !ok {
		return fmt.Errorf("%s: %w", collID, errs.ErrNotFound)
	}
	newName, err := config.SnippetDefineName(text)
	if err != nil {
		return err
	}
	if newName != loc.Define {
		changes, err := m.RenameDefine(loc.File, loc.Define, newName)
		if err != nil {
			return err
		}
		if err := a.writeChanges(m, changes); err != nil {
			return err
		}
		m = a.Model()
		if m == nil {
			return errs.ErrNotFound
		}
		collID = loc.File + "#" + newName
	}
	changes, err := m.ReplaceSnippet(collID, text)
	if err != nil {
		return err
	}
	return a.writeChanges(m, changes)
}

// ReplaceFieldSnippet 替换一个字段的值区间；校验在 config 层。
func (a *App) ReplaceFieldSnippet(fieldID, text string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.ReplaceFieldSnippet(fieldID, text)
	})
}

// AddFileSystem 向 file-systems 集合插入骨架记录。
func (a *App) AddFileSystem(collID string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddFileSystem(collID)
	})
}

// AddForkexecArg 在 forkexec start 的 argv 末尾添加一个字符串参数。
func (a *App) AddForkexecArg(fieldID, value string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddForkexecArg(fieldID, value)
	})
}

// RemoveForkexecArg 移除 forkexec start 的一个参数。
func (a *App) RemoveForkexecArg(fieldID string, index int) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.RemoveForkexecArg(fieldID, index)
	})
}

// Landing returns the landing choice for an addition.
func (a *App) Landing(kind config.Kind, module string) (config.Landing, error) {
	m := a.Model()
	if m == nil {
		return config.Landing{}, errs.ErrNotFound
	}
	return m.SuggestLanding(kind, module)
}

// AddCatalogItem writes the selected result and any new collection as one history entry.
func (a *App) AddCatalogItem(kind config.Kind, to config.LandingOption, module, name string, needsConfig bool) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.AddCatalogItem(kind, to, module, name, needsConfig)
	})
}

// CreateCollection writes the new collection file and the entry's new reference.
func (a *App) CreateCollection(layer config.Layer, kind config.Kind, channel, category, title, module string) (string, error) {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	m := a.Model()
	if m == nil {
		return "", errs.ErrNotFound
	}
	changes, id, err := m.CreateCollection(layer, kind, channel, category, title, module)
	if err != nil {
		return "", err
	}
	return id, a.writeChanges(m, changes)
}

// FindChannels returns one page from the online channel directory.
func (a *App) FindChannels(ctx context.Context, query string) ([]catalog.Channel, error) {
	page, err := a.catalog.SearchChannels(ctx, query, 1, 20)
	return page.Items, err
}

// SearchPackagesOnline and SearchServicesOnline query the online
// directory for packages and services the local channels do not carry.
// The interface merges these answers under the local index hits; the
// answers come from a cache-aware client, so a repeated query is cheap.
func (a *App) SearchPackagesOnline(ctx context.Context, query string) ([]catalog.Package, error) {
	page, err := a.catalog.SearchPackages(ctx, query, 1, 20)
	return page.Items, err
}

func (a *App) SearchServicesOnline(ctx context.Context, query string) ([]catalog.Service, error) {
	page, err := a.catalog.SearchServices(ctx, query, 1, 20)
	return page.Items, err
}

// ChannelSnippet finds the subscription snippet of a channel in the
// online directory by exact name. Adding a package of an unsubscribed
// channel asks for this snippet to write the channel first.
func (a *App) ChannelSnippet(ctx context.Context, name string) (string, error) {
	page, err := a.catalog.SearchChannels(ctx, name, 1, 20)
	if err != nil {
		return "", err
	}
	for _, ch := range page.Items {
		if ch.Name == name && ch.SubscriptionSnippet != "" {
			return ch.SubscriptionSnippet, nil
		}
	}
	return "", fmt.Errorf("在线目录没有 %s 的订阅片段: %w", name, errs.ErrNotFound)
}

// RefreshSnapshot collects the live state on a goroutine.
func (a *App) RefreshSnapshot() {
	if a.withoutWindow() {
		return
	}
	a.mu.Lock()
	if a.snapshotCancel != nil {
		a.snapshotCancel()
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	a.snapshotCancel = cancel
	a.snapshotRevision++
	rev := a.snapshotRevision
	a.mu.Unlock()
	a.wg.Go(func() {
		defer cancel()
		snap := guixstate.Collect(ctx, guixstate.Options{})
		if ctx.Err() != nil {
			return
		}
		a.mu.Lock()
		if rev != a.snapshotRevision {
			a.mu.Unlock()
			return
		}
		prev := a.snapshot
		a.snapshot = snap
		if prev == nil || prev.SystemConfig != snap.SystemConfig || prev.HomeConfig != snap.HomeConfig {
			a.deployMarkEpoch++
		}
		hasRepo := a.repo != nil
		a.mu.Unlock()
		a.emit(Event{Kind: SnapshotReady})
		if hasRepo {
			a.RefreshPending()
		}
	})
}

// Snapshot is the last collected state, nil before the first.
func (a *App) Snapshot() *guixstate.Snapshot {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.snapshot
}

// RefreshPending bundles the entry, diffs it against the current generation,
// and precomputes the semantic diff off the UI thread.
func (a *App) RefreshPending() {
	if a.withoutWindow() {
		return
	}
	a.mu.Lock()
	if a.pendingCancel != nil {
		a.pendingCancel()
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	a.pendingCancel = cancel
	a.pendingRevision++
	rev, model, snap, epoch := a.pendingRevision, a.model, a.snapshot, a.deployMarkEpoch
	a.mu.Unlock()
	if model == nil {
		cancel()
		return
	}
	a.wg.Go(func() {
		defer cancel()
		a.pendingMu.Lock()
		a.mu.Lock()
		obsolete := rev != a.pendingRevision
		if a.baselineCaches == nil {
			a.baselineCaches = map[string]baselineCache{}
		}
		caches := a.baselineCaches
		a.mu.Unlock()
		if obsolete || ctx.Err() != nil {
			a.pendingMu.Unlock()
			return
		}
		pending, sem, err := pendingNowCached(ctx, model, snap, caches, epoch)
		a.pendingMu.Unlock()
		if ctx.Err() != nil {
			return
		}
		a.mu.Lock()
		if rev != a.pendingRevision || model != a.model || snap != a.snapshot {
			a.mu.Unlock()
			return
		}
		a.pending = pending
		a.pendingSem = sem
		a.mu.Unlock()
		a.emit(Event{Kind: PendingReady, Err: err})
	})
}

// WaitIdle 等后台任务（写仓库 tmp/ 的 bundle 展开等）全部结束。
// 测试在拆 TempDir 前调用；窗口关闭时同样应调用。
func (a *App) WaitIdle() {
	a.wg.Wait()
}

func pendingNow(m *config.Model, snap *guixstate.Snapshot, cache *baselineCache) (deploy.Pending, error) {
	caches := map[string]baselineCache{}
	if cache != nil && cache.valid {
		caches["system"] = *cache
		caches["home"] = *cache
	}
	p, _, err := pendingNowCached(context.Background(), m, snap, caches, 0)
	if cache != nil {
		if c, ok := caches["system"]; ok {
			*cache = c
		}
	}
	return p, err
}

func pendingNowCached(ctx context.Context, m *config.Model, snap *guixstate.Snapshot, caches map[string]baselineCache, epoch uint64) (deploy.Pending, PendingSem, error) {
	var sysCurrent, homeCurrent string
	if snap != nil {
		sysCurrent, homeCurrent = snap.SystemConfig, snap.HomeConfig
	}
	sysCache := caches["system"]
	system, err := pendingLayerComparison(ctx, m, m.Repo.Entry, "system", sysCurrent, generationTime(snap, guixstate.System), &sysCache, epoch)
	caches["system"] = sysCache
	if err != nil {
		return deploy.Pending{}, PendingSem{}, err
	}
	var sem PendingSem
	if system.Changed() {
		sem.System = config.SemDiff(system.Old.Text, system.New.Text)
	}
	home := deploy.Comparison{}
	if m.Repo.HomeEntry != "" && !m.EmbeddedHome {
		homeCache := caches["home"]
		home, err = pendingLayerComparison(ctx, m, m.Repo.HomeEntry, "home", homeCurrent, generationTime(snap, guixstate.Home), &homeCache, epoch)
		caches["home"] = homeCache
		if err != nil {
			return deploy.Pending{}, PendingSem{}, err
		}
		if home.Changed() {
			sem.Home = config.SemDiff(home.Old.Text, home.New.Text)
		}
	}
	return deploy.Pending{System: system, Home: home}, sem, nil
}

// generationTime 取当前世代的创建时间：基线扫描的时间上限。取不到
// （快照未收集）时为零值，扫描不按时间过滤。
func generationTime(snap *guixstate.Snapshot, layer guixstate.Layer) time.Time {
	if snap == nil {
		return time.Time{}
	}
	if gen, ok := snap.CurrentGeneration(layer); ok {
		return gen.Time
	}
	return time.Time{}
}

// baselineCache caches baseline resolution and expansion per layer. The key
// tracks generation bytes, deploy timestamp and deployMarkEpoch (never
// HistoryTip), so routine config edits keep a 100% cache hit rate.
type baselineCache struct {
	key      string
	expanded []byte
	valid    bool
}

func pendingLayerComparison(ctx context.Context, m *config.Model, entry, layer, current string, deployedAt time.Time, cache *baselineCache, epoch uint64) (deploy.Comparison, error) {
	if entry == "" {
		return deploy.Comparison{}, nil
	}
	abs := m.Repo.Abs(entry)
	newText, err := expandTextModel(m, entry, abs)
	if err != nil {
		return deploy.Comparison{}, err
	}
	if current == "" {
		return deploy.Comparison{New: deploy.FileText{Path: abs, Text: newText}}, nil
	}
	genBytes, err := os.ReadFile(current)
	if err != nil {
		return deploy.Comparison{}, err
	}
	if !bundle.HasLoads(genBytes) {
		return deploy.Comparison{
			Old: deploy.FileText{Path: current, Text: string(genBytes)},
			New: deploy.FileText{Path: abs, Text: newText},
		}, nil
	}
	expanded := cache.baselineText(ctx, m, entry, layer, genBytes, deployedAt, epoch)
	if expanded == nil {
		entryBytes, err := os.ReadFile(abs)
		if err != nil {
			return deploy.Comparison{}, err
		}
		return deploy.Comparison{
			Old: deploy.FileText{Path: current, Text: string(genBytes)},
			New: deploy.FileText{Path: abs, Text: string(entryBytes)},
		}, nil
	}
	return deploy.Comparison{
		Old: deploy.FileText{Path: current, Text: string(expanded)},
		New: deploy.FileText{Path: abs, Text: newText},
	}, nil
}

func (c *baselineCache) baselineText(ctx context.Context, m *config.Model, entry, layer string, genBytes []byte, deployedAt time.Time, epoch uint64) []byte {
	if c == nil {
		return nil
	}
	genSum := sha256.Sum256(genBytes)
	key := fmt.Sprintf("%s\x00%s\x00%s\x00%d\x00%d", layer, entry, hex.EncodeToString(genSum[:]), deployedAt.Unix(), epoch)
	if c.valid && c.key == key {
		return c.expanded
	}
	c.key, c.valid = key, true
	c.expanded = nil
	g := deploy.Git{Dir: m.Repo.Root}
	tree, _, err := deploy.ResolveBaseline(g, ctx, entry, layer, genBytes, deployedAt)
	if err != nil || tree == nil {
		return nil
	}
	expanded, err := deploy.ExpandBaseline(tree, entry)
	if err != nil {
		return nil
	}
	c.expanded = expanded
	return expanded
}

// expandTextModel expands the working-tree entry in memory using m.Files when
// size and mtime still match disk, falling back to reading the updated file.
func expandTextModel(m *config.Model, entryRel, entryAbs string) (string, error) {
	if m != nil && len(m.Files) > 0 {
		reader := func(name string) ([]byte, error) {
			clean := path.Clean(strings.TrimPrefix(name, "./"))
			disk := filepath.Join(m.Repo.Root, filepath.FromSlash(clean))
			if f := m.Files[clean]; f != nil && f.Data != nil && !f.ModTime.IsZero() {
				if info, err := os.Lstat(disk); err == nil && info.Mode().IsRegular() && info.Size() == f.Size && info.ModTime().Equal(f.ModTime) {
					return f.Data, nil
				}
			}
			return os.ReadFile(disk)
		}
		if res, err := bundle.ExpandTree(entryRel, reader); err == nil {
			return string(res.Bytes), nil
		}
	}
	return expandText(entryAbs)
}

func expandText(entryAbs string) (string, error) {
	res, err := bundle.Expand(bundle.Options{Entry: entryAbs})
	if err != nil {
		return "", err
	}
	return string(res.Bytes), nil
}

// Pending is the last computed pending diff.
func (a *App) Pending() deploy.Pending {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.pending
}

// PendingSem returns the precomputed semantic diff entries for Pending.
func (a *App) PendingSem() PendingSem {
	a.mu.Lock()
	defer a.mu.Unlock()
	return PendingSem{
		System: slices.Clone(a.pendingSem.System),
		Home:   slices.Clone(a.pendingSem.Home),
	}
}

// Plan is the pipeline plan for the repository and the settings. Flag
// groups the settings leave empty fall back to the defaults, so a
// deploy never loses the flags its step requires.
func (a *App) Plan() deploy.Plan {
	a.mu.Lock()
	repo, model, s := a.repo, a.model, a.settings.clone().withDefaults()
	a.mu.Unlock()
	plan := deploy.Plan{
		Guix:            guixstate.GuixPath(),
		KeepGenerations: s.KeepGenerations,
		SystemFlags:     strings.Fields(s.SystemFlags),
		BuildFlags:      strings.Fields(s.BuildFlags),
		HomeFlags:       strings.Fields(s.HomeFlags),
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
		plan.LoadPaths = planLoadPaths(repo, model)
	}
	return plan
}

// planLoadPaths turns the repository's -L directories and the ones Load
// detected into absolute paths, dropping any that resolve outside the
// repository root. No directories means nil, so a repository that declares
// none plans exactly as it did before.
func planLoadPaths(repo *config.Repo, model *config.Model) []string {
	rels := repo.LoadPaths
	if model != nil && len(model.DetectedLoadPaths) > 0 {
		rels = append(slices.Clone(rels), model.DetectedLoadPaths...)
	}
	if len(rels) == 0 {
		return nil
	}
	realRoot, err := filepath.EvalSymlinks(repo.Root)
	if err != nil {
		return nil
	}
	var paths []string
	seen := make(map[string]bool, len(rels))
	for _, rel := range rels {
		if rel == "" {
			continue
		}
		abs := repo.Abs(rel)
		real, err := filepath.EvalSymlinks(abs)
		if err != nil {
			continue
		}
		if !pathInside(realRoot, real) {
			continue
		}
		if seen[real] {
			continue
		}
		seen[real] = true
		paths = append(paths, abs)
	}
	if len(paths) == 0 {
		return nil
	}
	return paths
}

// pathInside reports whether real is root itself or a descendant of it.
// Both sides are already resolved, so a sibling with the same prefix is not
// inside.
func pathInside(root, real string) bool {
	return real == root || strings.HasPrefix(real, root+string(filepath.Separator))
}

// publishRefresh applies one result if it still owns the latest request.
func (a *App) publishRefresh(current *uint64, revision uint64, event Event, update func()) bool {
	a.mu.Lock()
	if *current != revision {
		a.mu.Unlock()
		return false
	}
	if update != nil {
		update()
	}
	a.mu.Unlock()
	a.emit(event)
	return true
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
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.SetItemDoc(collID, index, lines)
	})
}

func expandEntry(entry string) (string, error) {
	result, err := bundle.Expand(bundle.Options{Entry: entry})
	if err != nil {
		return "", err
	}
	dest := bundle.DefaultDestination(entry)
	return bundle.Write(dest.Dir, dest.Name, result.Bytes)
}

// GitState returns the branch and file statuses of one open repository.
func (a *App) GitState() GitState {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.repo == nil {
		return GitState{}
	}
	return GitState{Root: a.repo.Root, Branch: a.branch, Entries: slices.Clone(a.gitStatus), StashCount: a.gitStash}
}
