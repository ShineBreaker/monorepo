// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	_ "embed"
	"errors"
	"fmt"
	"net/url"
	"os"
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
	return repo != nil && isGitRepo(repo.Root)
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
	return (deploy.Git{Dir: repo.Root}).Init(context.Background())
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
	a.mu.Lock()
	a.repo, a.model = repo, model
	a.gitRevision++
	a.filesRevision++
	a.filePaths = nil
	a.indexRevision++
	a.pluginRevision++
	a.gitStatus, a.branch = nil, ""
	a.indexes, a.kernels, a.firmwares = nil, nil, nil
	a.plugins, a.pluginStates = nil, nil
	a.pending = deploy.Pending{}
	a.settings.RepoPath = repo.Root
	a.mu.Unlock()
	a.emit(Event{Kind: ModelLoaded})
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

// rereadAll 全量重建模型并原子替换：发布后不再被修改的模型才能被
// pendingNow 等 goroutine 无锁地并发读取。
func (a *App) rereadAll() {
	a.mu.Lock()
	repo := a.repo
	a.mu.Unlock()
	if repo == nil {
		return
	}
	model, err := loadRepository(repo.Root)
	if err != nil {
		a.emit(Event{Kind: ModelLoaded, Err: err})
		return
	}
	a.mu.Lock()
	a.repo, a.model = model.Repo, model
	a.mu.Unlock()
	a.RefreshFiles()
	a.emit(Event{Kind: ModelLoaded})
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
// managed files onto the history chain, and rereads the model. Editing is
// writing: there is no staging, the history chain is the undo journal.
// The caller holds repoMu. config.Write validates the batch before replacing individual files.
func (a *App) writeChanges(m *config.Model, changes []config.Change) error {
	if len(changes) == 0 {
		return nil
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
	a.snapshotAfterWrite(m, files, changeSummary(changes))
	a.rereadAll()
	a.RefreshPending()
	a.GitStatus()
	return nil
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
func (a *App) snapshotAfterWrite(m *config.Model, files []string, summary string) {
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
		if err := a.WriteRepoFile(f.Path, f.Data, [32]byte{}, WriteFileOptions{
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
	if err := a.edit(func(cur *config.Model) ([]config.Change, error) {
		fresh, err := cur.PlanSimpleService(collID, spec)
		if err != nil {
			return nil, err
		}
		return fresh.Changes, nil
	}); err != nil {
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
	a.snapshotRevision++
	rev := a.snapshotRevision
	a.mu.Unlock()
	a.wg.Go(func() {
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		snap := guixstate.Collect(ctx, guixstate.Options{})
		a.mu.Lock()
		if rev != a.snapshotRevision {
			a.mu.Unlock()
			return
		}
		a.snapshot = snap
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

// RefreshPending bundles the entry and diffs it against the current
// generation on a goroutine.
func (a *App) RefreshPending() {
	if a.withoutWindow() {
		return
	}
	a.mu.Lock()
	a.pendingRevision++
	rev, model, snap := a.pendingRevision, a.model, a.snapshot
	a.mu.Unlock()
	if model == nil {
		return
	}
	a.wg.Go(func() {
		a.pendingMu.Lock()
		a.mu.Lock()
		obsolete := rev != a.pendingRevision
		a.mu.Unlock()
		if obsolete {
			a.pendingMu.Unlock()
			return
		}
		pending, err := pendingNow(model, snap, &a.baselineCache)
		a.pendingMu.Unlock()
		a.mu.Lock()
		if rev != a.pendingRevision || model != a.model || snap != a.snapshot {
			a.mu.Unlock()
			return
		}
		a.pending = pending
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
	var sysCurrent, homeCurrent string
	if snap != nil {
		sysCurrent, homeCurrent = snap.SystemConfig, snap.HomeConfig
	}
	system, err := pendingLayerComparison(m, m.Repo.Entry, "system", sysCurrent, generationTime(snap, guixstate.System), cache)
	if err != nil {
		return deploy.Pending{}, err
	}
	// 内嵌在系统配置里的 Home 没有独立的对比：它随系统 reconfigure 一起
	// 激活，没有自己的世代配置文件，改动已经算在系统层的展开里（与
	// applySteps 跳过独立 Home 步是同一条规则）。拿它去比独立世代的配置，
	// 只会得到空旧侧，把整份 Home 报成待应用。
	home := deploy.Comparison{}
	if m.Repo.HomeEntry != "" && !m.EmbeddedHome {
		home, err = pendingLayerComparison(m, m.Repo.HomeEntry, "home", homeCurrent, generationTime(snap, guixstate.Home), cache)
		if err != nil {
			return deploy.Pending{}, err
		}
	}
	return deploy.Pending{System: system, Home: home}, nil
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

// baselineCache 缓存基线解析与展开：key 是世代字节加历史链尖端，任一
// 变化都可能换基线。解析失败的负结果同样缓存，重算不反复跑 git。
type baselineCache struct {
	key      string
	expanded []byte // 基线树的展开产物；nil 表示没有可用基线
	valid    bool
}

// pendingLayerComparison 装配一层的两侧文本。能展开时比展开产物：
// 新侧是工作树入口的内存展开，旧侧按世代形态三选一——世代本身是
// 单文件（早期扁平部署）它就是旧侧；世代是模块化入口时从 git 对象
// 库解析部署基线树并展开；基线不可解析退回入口级对比，保住导入等
// 入口事实但不假装看得到模块改动。两侧必须同一形态，混比会产生
// 数百条假新增，正是本函数要消除的统计错误。
func pendingLayerComparison(m *config.Model, entry, layer, current string, deployedAt time.Time, cache *baselineCache) (deploy.Comparison, error) {
	if entry == "" {
		return deploy.Comparison{}, nil
	}
	abs := m.Repo.Abs(entry)
	newText, err := expandText(abs)
	if err != nil {
		return deploy.Comparison{}, err
	}
	if current == "" {
		// 尚无世代：对空的新系统，一切都是新增。
		return deploy.Comparison{New: deploy.FileText{Path: abs, Text: newText}}, nil
	}
	genBytes, err := os.ReadFile(current)
	if err != nil {
		return deploy.Comparison{}, err
	}
	if !bundle.HasLoads(genBytes) {
		// 世代保存的已是展开产物（扁平部署）：两侧天然同形态。
		return deploy.Comparison{
			Old: deploy.FileText{Path: current, Text: string(genBytes)},
			New: deploy.FileText{Path: abs, Text: newText},
		}, nil
	}
	expanded := cache.baselineText(m, entry, layer, genBytes, deployedAt)
	if expanded == nil {
		// 基线不可解析的模块化世代：只能入口级对比。两侧的原始
		// 入口字节通常逐字节相同，Changed 为假，界面配说明文字。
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

// baselineText 解析并展开部署基线，按世代字节与历史链尖端缓存。
// 解析不到或展开失败都返回 nil，调用方退回入口级对比。
func (c *baselineCache) baselineText(m *config.Model, entry, layer string, genBytes []byte, deployedAt time.Time) []byte {
	if c == nil {
		return nil
	}
	g := deploy.Git{Dir: m.Repo.Root}
	tip := g.HistoryTip(context.Background())
	key := layer + "\x00" + string(genBytes) + "\x00" + tip
	if c.valid && c.key == key {
		return c.expanded
	}
	c.key, c.valid = key, true
	c.expanded = nil
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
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

// expandText 在内存里展开入口，不写 tmp/。展开失败（load 缺失、
// 循环）时错误上浮，比静默退回入口级诚实。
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
