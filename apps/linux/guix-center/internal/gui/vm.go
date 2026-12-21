// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"time"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/plugin"
)

// Issue locates a configuration diagnostic for the overview.
type Issue struct {
	File    string
	Line    int
	Message string
}

type Overview struct {
	SystemNumber        int
	SystemTime          time.Time
	SystemLabel         string
	Kernel              string
	HomeNumber          int
	HomeTime            time.Time
	PendingCount        int // files whose bundle differs from the current generation
	Uncommitted         int // git entries
	FreeBytes           uint64
	GuixRevisionDiffers bool // current and locked Guix commits are both known and differ
	ChannelCurrent      string
	ChannelLocked       string
	RepoPath            string
	RepoBranch          string
	Jobs                []RecentJob
}

// RecentJob is one recent job in the overview.
type RecentJob struct {
	Title  string
	State  string // running, done, failed, cancelled
	When   time.Time
	Detail string
}

// HistoryRow is one generation.
type HistoryRow struct {
	Number   int
	Time     time.Time
	Label    string
	Channels string // "guix ee51a3f · jeans 31625cb"
	Config   string
	Current  bool
}

// ChannelRow is one channel.
type ChannelRow struct {
	Name   string
	URL    string
	Branch string
	Commit string
	// Locked 是 channel.lock 钉住的提交（短哈希），空表示没有锁文件。
	// 索引与部署对齐的是它；与 Commit（已部署世代）不一致时界面标出。
	Locked string
	// Behind is how many commits the pinned commit lags the branch, -1 unknown.
	Behind int
	// Pinned 表示 channels.scm 的声明写死了 (commit …)：浮动更新动不了它。
	Pinned bool
	// Declared 表示频道在仓库的 channels.scm 有 (channel …) 声明；只在
	// 机器部署里出现而没有声明的频道不能单独更新。
	Declared bool
}

// Collection is a package or service collection card.
type Collection struct {
	ID    string
	Title string
	Kind  string // packages, services, strings, alist
	// File 是集合所在文件的仓库相对路径：条目级分类之外的归类
	// （modify-services 这类无条目集合）按文件名事实域用它。
	File     string
	Layer    string // system, home
	Channel  string // clustering level 1
	Category string // clustering level 2
	Doc      string
	// Domain is the descriptor's explicit domain, "" when none.
	Domain string
	// Define is the top-level define the collection lives in, "" for an
	// environment-level collection with no movable source.
	Define string
	// Descriptor is the id of the manual that registered the collection,
	// "" while it is unregistered.
	Descriptor string
	Groups     []ItemGroup
	Count      int
	// MachineSlices are append arguments that read a machine archive key
	// holding a list; the page shows them as read-only segments.
	MachineSlices []MachineRef
	Expressions   []sourceExpression
	// FileSystems lists the mount records of a FileSystems collection.
	FileSystems []FileSystemEntry
	// Replica 是循环生成集合：实例名只读列出，模板字段可编辑，
	// 实例清单可增删。非循环生成为 nil。
	Replica *Replica
	// Modify 非空时这是 modify-services 集合：子句与隐式基准的呈现。
	Modify *ModifySpec
	// SourceText 是这个集合生成它的 define 原文（含文档注释），
	// 供「查看代码片段」对话框渲染。
	SourceText string
	// InheritedFrom 非空时表示该集合继承自父记录 define（如 %base-os）。
	InheritedFrom string
}

// Replica is the view of a loop-generated collection.
// ModifySpec 是 modify-services 集合的呈现模型：基准变量、子句与
// 隐式服务的只读枚举。
type ModifySpec struct {
	Base             string
	Clauses          []ModifyClause
	ImplicitServices []ImplicitService
}

// ModifyClause 是 modify-services 的一条子句。Kind 为 delete 或 replace；
// Record 为真时替换是普通配置记录，字段走内联编辑，否则走代码片段。
type ModifyClause struct {
	Kind     string
	TypeName string
	Record   bool
	Index    int // 子句在 modify-services 里的序号，写路径的键
}

// ImplicitService 是隐式基准清单的一项；Note 标注条件分支或变量身份。
type ImplicitService struct {
	TypeName string
	Note     string
}

type Replica struct {
	Var       string   // the loop variable (tty)
	Instances []string // instance names in list order
}

type sourceExpression struct {
	file, text, collectionID string
	line                     int
}

// ItemGroup is a ";; 分类" group inside a collection.
type ItemGroup struct {
	Label string
	Items []Item
}

// Item is one entry of a collection.
type Item struct {
	Text     string
	Note     string // for services: channel · module; for packages: installed version
	On       bool   // services: enabled
	Added    bool   // packages: already in the config (for catalog results)
	Index    int    // the item's index in its collection, across groups
	ToggleID string // services: the model's toggle id, "" when none
	// Domain is the config page a service entry belongs to: "network",
	// "desktop", "system" or "" when the type could not be classified.
	Domain string
	// OriginFile is the file the entry's bytes live in. It differs from
	// the collection file when the entry came through a symbol reference.
	OriginFile string
	HasFields  bool   // services: this entry has a configuration record, a list configuration, or schema defaults
	Bare       bool   // services: no configuration argument; the schema defaults are what orbits
	Sub        string // alist: the value half of the pair
	// SubKind is the kind of an alist value: string, symbol, number, bool,
	// list or quote. Only the scalar kinds are edited in the page; a list
	// or quote is read-only and links to the source snippet.
	SubKind string
	// VarRef marks a package entry that is a package variable of the
	// repository rather than a specification string; its Details button
	// opens the define's source instead of the online catalog.
	VarRef bool
	// Doc is the comment block directly above the entry in the source:
	// the entry's own explanation, as distinct from the collection's
	// two-line documentation. Empty when the entry has none.
	Doc string
}

// ServiceConfig is the structured non-record configuration of one service
// entry: alists, string lists, file maps, and common simple-service payloads.
// Entries are in document order and each Index addresses the model's pair or
// item list.
type ServiceConfig struct {
	Kind        string // "pairs", "strings", "filemap", "guix-extension", "shepherd-timer", "hosts", "profile-packages", "udev-rules", "special-file"
	Entries     []ServiceConfigEntry
	SchemaKnown bool // the channel index has a field schema for the type
	Hosts       []config.HostEntry
	Timers      []config.ShepherdTimerEntry
	GuixExt     *config.GuixExtensionConfig
	SpecialFile *config.SpecialFileConfig
	UdevRule    *config.UdevRuleConfig
}

// ServiceConfigEntry is one pair (Key and Value) or one string (Value).
// Kind is the node kind: string, symbol, number and bool are edited inline;
// list and quote are computed values shown read-only.
type ServiceConfigEntry struct {
	Key   string
	Value string
	Kind  string
	Index int
	// TargetBase and TargetSubs are the parts of a file-append target of a
	// file-map entry: the base expression's source and the sub path
	// strings. TargetBase is empty when the target has another shape, and
	// Value carries its raw source then. ValueRaw is the pair's raw source
	// value passed back unchanged when only the key is edited.
	TargetBase string
	TargetSubs []string
	ValueRaw   string
}

// FileSystemEntry is one (file-system …) record of a FileSystems
// collection. ReadOnly marks a record expanded from a map template; its
// Fields are display-only. A literal record's Fields are ordinary editable
// fields.
type FileSystemEntry struct {
	MountPoint string
	Device     string
	Type       string
	Options    string
	ReadOnly   bool
	Fields     []Field
}

// Field is one scalar setting card.
type Field struct {
	ID      string
	Title   string
	Doc     string
	Value   string
	Options []string // enum
	Kind    string   // bool, int, string, enum, string-list
	IsSet   bool     // false: the value shown is the schema's default, not written yet
	Opaque  bool     // the default is a reference or computation: read-only
	Ref     bool     // the value node is a bare symbol: a variable reference, snippet-only
	LoopVar bool     // replica templates: the field carries the loop variable
	// ReplicaColl 非空时这个字段是循环生成集合的模板字段，
	// 编辑走 SetReplicaField 而不是 SetField。
	ReplicaColl string
	// 服务字段的归属；空表示这是配置页的普通字段。
	ServiceColl  string
	ServiceIndex int
	ConfigType   string
	FieldName    string // Scheme field name, independent of the translated title
	// 复合值（append/cons/cons*）：按锚定列表编辑。
	Append  bool
	Anchors []ListAnchor
	// Machine 非空时这个字段是机器档案键的视图：值来自档案，编辑写回
	// 档案文件，引用本身不动，所有消费点跟着档案变。
	Machine *MachineRef
	// MachineRefsInComposite 是复合值内部引用的机器档案键，只读标注
	// 用；复合值的编辑仍走代码片段。
	MachineRefsInComposite []string
	// Argv 非空时字段是 forkexec 构造函数的 start：程序与参数分开展示，
	// 只有字符串字面量参数可编辑。
	Argv *ForkexecArgv
	// CollectionRef 非空时字段值只是该集合 define 的引用：编辑在集合
	// 自己的板块，这里显示跳转链接而不是编辑器。
	CollectionRef string
	// CollectionSection 是 CollectionRef 所在板块的 id（说明书 descriptor），
	// 空表示没有专属板块。
	CollectionSection string
	// Symbols 是字段值中引用的仓库顶层 define 或局部 let 绑定，供 Define Peek 速览编辑。
	Symbols []config.SymbolInfo
	// Assets 是字段值中引用的外部脚本/配置文件或内嵌 plain-file。
	Assets []config.AssetRef
	// InheritedFrom 非空时表示该字段通过 (inherit <sym>) 继承自父记录。
	InheritedFrom string
}

// ForkexecArgv is a #~(make-forkexec-constructor …) start split into its
// program and arguments. Kind labels a reference: string, file-append,
// local-file, symbol, gexp or list.
type ForkexecArgv struct {
	Program ArgvValue
	Args    []ArgvValue
}

// ArgvValue is one program or argument of a forkexec start.
type ArgvValue struct {
	Text     string
	Kind     string
	Editable bool
}

// MachineRef 是机器档案引用在界面上的形态：键、是否必填、默认值、档案
// 文件、键是否存在、档案值的种类与列表项数。
type MachineRef struct {
	Key      string
	Required bool
	Default  string
	File     string
	Found    bool
	Kind     string
	Count    int
}

// ListAnchor 是复合值的一个部分。
type ListAnchor struct {
	Editable bool
	Items    []string
	// ItemQuoted 平行于 Items：字符串条目为 true（界面显示去引号后的
	// 文本，写回时加引号并转义）；符号与计算形式为 false，行内编辑
	// 按原文写回。
	ItemQuoted []bool
	Head       string
	// Machine 非空时这个锚点是机器档案提供的列表切片，只读显示项数。
	Machine *MachineRef
}

// CatalogResult is one online directory hit.
type CatalogResult struct {
	Name        string
	Version     string
	Synopsis    string
	Channel     string
	Module      string
	Category    string
	ConfigType  string // exact configuration record constructor from channeldb, "" for extension types
	Extension   bool   // true when this service type has no *-configuration record (simple-service target)
	NeedsConfig bool
	Added       bool // already in the config
	Installed   bool // installed in a local profile
	Online      bool // 在线目录的命中：本地索引没有它，添加前可能要先订阅频道
}

// Source feeds the pages. app will implement it; fake does for now.
type Source interface {
	Overview() Overview
	History(layer guixstate.Layer) []HistoryRow
	CompareGenerations(layer guixstate.Layer, from, to int) (deploy.Comparison, error)
	// Snapshots lists the edit history chain, newest first.
	Snapshots() ([]deploy.Commit, error)
	Channels() []ChannelRow
	// IndexesBuilding reports whether the channel index cache is rebuilding.
	IndexesBuilding() bool
	GitState() app.GitState
	Collections() []Collection
	Fields(group string) []Field
	Search(kind, query string) []CatalogResult
	// SearchOnline queries the online directory for the same kind; the
	// shell merges these hits under the local ones, Online flagged.
	SearchOnline(kind, query string) ([]CatalogResult, error)
	FindChannels(query string) ([]catalog.Channel, error)
	HasChannel(name string) bool
	// ChannelSnippet looks up the exact channel's subscription snippet
	// in the online directory, empty when the directory does not carry it.
	ChannelSnippet(name string) (string, error)
	// InConfig names the entries of kind already in the configuration;
	// services carry the -service-type suffix, matching catalog results.
	InConfig(kind string) map[string]bool
	Settings() app.Settings
	Pending() deploy.Pending
	// Files lists source files. File reads the preview and its editable definitions.
	Files() []string
	File(path string) (string, []string, error)
	RefreshFiles()
	// GitChangeTexts reads the two texts of one status entry's change:
	// HEAD against the index for staged, the index against the worktree
	// otherwise. The files page compares and summarizes them.
	GitChangeTexts(root string, entry deploy.GitStatusEntry, staged bool) (deploy.Comparison, error)
	// Jobs lists the session's jobs, newest first.
	Jobs() []JobLine
	// ModifyClauseFields lists the record fields of one replace clause of
	// a modify-services collection, keyed by the clause index.
	ModifyClauseFields(collID string, clause int) []Field
	// ServiceFields lists the configuration fields of one service entry
	// in one collection (index across groups), nil when it has no
	// configuration or is not written yet. A bare entry with a channel
	// schema still lists the schema's defaults.
	ServiceFields(collID string, index int) []Field
	// ServiceConfig is the alist or string-list configuration of one
	// service entry, nil when it has a configuration record, no
	// configuration, or a shape the model cannot read.
	ServiceConfig(collID string, index int) *ServiceConfig
	// ServiceConfigSource is the source text of an entry's configuration
	// arguments, shown when ServiceConfig cannot read the shape.
	ServiceConfigSource(collID string, index int) string
	// ReplicaFields lists a replica collection's template fields.
	ReplicaFields(collID string) []Field
	// SourceSnippet is the define's source text with its doc comment.
	SourceSnippet(collID string) string
	// Issues lists what the model flagged while loading: broken
	// descriptors, layout suggestions. Empty when the load was clean.
	Issues() []Issue
	// PackageDetails is the metadata of one package for its expansion:
	// what the channel's own checkout says about it.
	PackageDetails(name string) *PackageInfo
	// PackageIcon is the app's icon from the freedesktop lookup chain,
	// nil while the load is in flight or there is none: the generic glyph
	// shows instead. Reads track the icon cache's generation, so a loaded
	// icon repaints its own element only.
	PackageIcon(name string) ui.ImageSource
	// PackageIconOrigin is where the icon came from, for the debug
	// tooltip. It is "" while there is no icon.
	PackageIconOrigin(name string) string
	// PackageSynopsis is the one-line pitch the channel index knows.
	PackageSynopsis(name string) string
	// ItemDoc is the comment block above one entry of a collection.
	ItemDoc(collID string, index int) string
}

// PackageInfo is a package's metadata as `guix package --show` tells it.
type PackageInfo struct {
	Name        string
	Version     string // the channel's version
	Synopsis    string
	Description string
	Channel     string
	Module      string
	Location    string
	HomePage    string
	License     string
	BuildSystem string
	Inputs      []string
}

// Section 是一个说明书声明的板块：侧栏一项，页面由字段、键值表
// 集合与动作按钮组成。内置板块由代码声明，用户板块由仓库的
// guix-center/modules/*/module.scm 声明，两者同机制。
type Section struct {
	ID    string
	Title string
	Icon  string
	Order int
}

// GitBacked is the source's git detection for the open repository; a
// source without it (the fake) never raises the non-git dialog.
type GitBacked interface {
	RepoIsGit() bool
}

// Sectioned 是 Source 的动态板块能力；说明书机制的数据入口。
type Sectioned interface {
	Sections() []Section
	SectionFields(id string) []Field
	SectionCollections(id string) []Collection
}

// PluginState is one discovered plugin with its latest scan. The pages read
// the plugin package's own types: a plugin's report is its data, not the
// interface's, so there is nothing to mirror.
type PluginState struct {
	Plugin plugin.Plugin
	State  plugin.State
}

// Plugins is a Source with plugins to show.
type Plugins interface {
	Plugins() []PluginState
}

// CodeLocator 提供顶层 define、集合与字段在源码文件中的精确 1-based 行号定位。
type CodeLocator interface {
	FileLocations(path string) (string, []config.DefineLocation, error)
	LocateDefine(name string) (config.DefineLocation, bool)
	LocateCollection(collID string) (config.DefineLocation, bool)
	LocateField(fieldID string) (config.DefineLocation, bool)
}

// AdvancedSource exposes M1-M4 capabilities: symbol graph lookup/peek,
// asset resolution and arbitrary repo file editing, entry-level snippets,
// extended simple-service payload mutations, scenario templates, and
// descriptor scripts/secrets. AppSource implements it; minimal test fakes
// do not have to.
type AdvancedSource interface {
	RepoFiles() []string
	ReadRepoFile(relPath string) (app.RepoFileContent, error)
	WriteRepoFile(relPath string, data []byte, expectedSHA [32]byte, opts app.WriteFileOptions) error
	LookupSymbol(file, name string) (config.SymbolInfo, bool)
	SymbolReferences(name string) []config.SymbolRef
	ReplaceLocalBinding(file string, start, end int, text string) error
	ServiceEntrySource(collID string, index int) string
	ReplaceServiceEntrySnippet(collID string, index int, text string) error
	ServiceAssets(collID string, index int) []config.AssetRef
	ServiceSymbols(collID string, index int) []config.SymbolInfo
	ModifyClauseSymbols(collID string, clause int) []config.SymbolInfo
	SetPlainFileContent(file string, nodeStart, nodeEnd int, content string) error
	AddServiceConfigString(collID string, index int, value string) error
	RemoveServiceConfigString(collID string, index, item int) error
	AddServiceHost(collID string, index int, ip, canonical string, aliases []string) error
	RemoveServiceHost(collID string, index, hostIndex int) error
	AddGuixSubstituteURL(collID string, index int, url string) error
	RemoveGuixSubstituteURL(collID string, index, urlIndex int) error
	SetSpecialFilePath(collID string, index int, path string) error
	AddShepherdServiceRecord(collID string, index int, provision string) error
	SuggestMissingImports(file, snippet string) []string
	EnsureFileModules(file string, modules []string) error
	PlanSimpleService(collID string, spec config.SimpleServiceSpec) (config.SimpleServicePlan, error)
	ApplySimpleService(collID string, spec config.SimpleServiceSpec) (string, error)
	SectionScripts(id string) []config.DescriptorScript
	SectionSecrets(id string) []config.DescriptorSecret
	Hosts() []config.RepoHost
	ActiveHost() string
	SelectHost(name string) error
	EmbeddedHome() bool
	OverrideInheritedField(fieldID, value string) error
}

// Actions are what the pages trigger; a Source may implement it, and the
// shell falls back to its fake jobs when it does not.
type Actions interface {
	// OpenRepo opens the repository at path, persistently: the path was
	// already written to the settings by the caller.
	OpenRepo(path string) error
	Apply() (string, error)
	ApplyHome() (string, error)
	Commit(root, message string) (string, error)
	GitSetStaged(root string, entry deploy.GitStatusEntry, staged bool) error
	GitStageAll(root string) error
	GitUnstageAll(root string) error
	GitStashPush(root string) error
	GitStashPop(root string) error
	Discard(root string, entry deploy.GitStatusEntry, expected string) error
	PrepareRollBack(layer guixstate.Layer, to int) (app.PreparedJob, error)
	// RestoreTo returns the managed files to one snapshot of the edit
	// history chain.
	RestoreTo(hash string) error
	// PullChannels runs guix pull -C channels.scm as a job. With names set
	// only those channels advance; the rest stay pinned at the deployed
	// commits. A successful pull rebuilds the channel indexes.
	PullChannels(names ...string) (string, error)
	// LockChannels writes guix describe -f channels into channel.lock.
	LockChannels() error
	// RefreshIndexesJob rebuilds the channel index cache as a job.
	RefreshIndexesJob() (string, error)
	GC() (string, error)
	LocateUpdate() (string, error)
	Prune() (string, error)
	Refresh()
	Landing(kind config.Kind, module string) (config.Landing, error)
	AddCatalogItem(kind config.Kind, to config.LandingOption, r CatalogResult) error
	// AddString appends one item to a strings or replica instance list.
	AddString(coll, item string) error
	AddChannel(snippet string) error
	RemoveChannel(name string) error
	RemoveItem(coll string, i int) error
	// RemoveModifyDelete removes one delete clause of a modify-services
	// define: the type returns to the implicit base list.
	RemoveModifyDelete(collID string, clause int) error
	SetToggle(id string, on bool) error
	SetField(id, value string) error
	SetServiceField(collID string, index int, configType, field, value string) error
	// SetServiceConfigPair edits one pair of an alist-shaped service config.
	SetServiceConfigPair(collID string, index, pair int, key, value string) error
	// SetServiceConfigString edits one item of a string-list-shaped service config.
	SetServiceConfigString(collID string, index, item int, value string) error
	// AddServiceConfigPair appends a minimal entry to a file-map config;
	// RemoveServiceConfigPair removes one. ReplaceServiceConfigPairValue
	// replaces one entry's value with exactly one form of source text.
	// RegisterCollections appends the unregistered collections to the
	// target manual's collections list.
	RegisterCollections(regs []config.Registration) error
	// InitGit runs git init in the opened repository after the user
	// consents in the non-git dialog.
	InitGit() error
	AddServiceConfigPair(collID string, index int) error
	RemoveServiceConfigPair(collID string, index, pair int) error
	ReplaceServiceConfigPairValue(collID string, index, pair int, text string) error
	// SetForkexecArg edits one string argument of a forkexec start.
	SetForkexecArg(fieldID string, index int, value string) error
	// MoveServices moves service entries into a domain define.
	MoveServices(items []config.ServiceRef, targetFile, targetDefine string) error
	// ReplaceSnippet replaces a collection's whole define source.
	ReplaceSnippet(collID, text string) error
	// FormatDefine reformats a collection's define in place.
	FormatDefine(collID string) error
	// ReplaceSnippetRenaming replaces the define source, renaming across
	// the repository when the snippet's define name changed.
	ReplaceSnippetRenaming(collID, text string) error
	// FormatFiles reformats every managed file; skipped names come back.
	FormatFiles() ([]string, error)
	// ReplaceFieldSnippet replaces one field's value byte range.
	ReplaceFieldSnippet(fieldID, text string) error
	// AddFileSystem inserts a skeleton record; AddForkexecArg and
	// RemoveForkexecArg edit a forkexec argv.
	AddFileSystem(collID string) error
	AddForkexecArg(fieldID, value string) error
	RemoveForkexecArg(fieldID string, index int) error
	// SetReplicaField edits one field of a replica template.
	SetReplicaField(collID, configType, field, value string) error
	SetPair(collID string, i int, key, value string) error
	// SetCollectionDoc 把集合 define 的文档注释改写为标题与正文两行；
	// 都空时整块删除。
	SetCollectionDoc(collID, title, body string) error
	// SetItemDoc rewrites the comment block above one entry: one slice
	// entry per line, an empty slice removes the block.
	SetItemDoc(collID string, index int, lines []string) error
	// SortCollection reorders a services or packages collection within
	// its groups: kind is "name" or "time", descending reverses it.
	SortCollection(collID, kind string, descending bool) error
	// ListSet 改写 append 字段锚定列表的一项原文；ListMove 把一项移到
	// 目标位置。item 文本由界面加引号成字符串形式。
	ListSet(fieldID string, anchor, item int, text string) error
	ListMove(fieldID string, anchor, item, to int) error
	CollectionSetItem(collID string, i int, text string) error
	CollectionMoveItem(collID string, i, to int) error
	// RunPluginAction calls one declared plugin action as a job.
	RunPluginAction(id, action string, args map[string]any) error
	ListInsert(fieldID string, anchor int, item string) error
	ListRemove(fieldID string, anchor, item int) error
}
