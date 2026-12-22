// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package config builds the model of a Guix config repository that the
// interface edits: the files, the collections one adds items to, the
// fields one sets, the toggles one flips, the imports, the channels and
// the descriptors that label them. Everything it knows about a repository
// comes from the shapes of its Scheme and from the optional descriptors;
// nothing is written for one repository in particular.
//
// Edit operations return byte-preserving Changes. The application writes
// them with Write and records the managed files in its snapshot history.
package config

import (
	"time"

	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// RepoHost names one selectable host configuration declared by
// guix-center/repo.scm (or discovered from defaults).
type RepoHost struct {
	Name      string   // host identifier (e.g., "thinkpad", "desktop")
	Title     string   // optional human-readable display title
	Entry     string   // repo-relative system entry .scm
	HomeEntry string   // repo-relative home entry .scm, "" when absent
	LoadPaths []string // optional host-specific repo-relative -L directories
}

// Repo is an opened config repository and its detected layout.
type Repo struct {
	Root          string     // absolute
	Entry         string     // relative path of the active system entry; the file guix evaluates
	HomeEntry     string     // relative path of the active home entry, "" when absent; kept for Home-only apply even when embedded in Entry
	Channels      string     // relative path of the channels file, "" when none
	Lock          string     // relative path of the lock file, "" when none
	ModulesDir    string     // "modules" when the directory exists, "" otherwise
	DescriptorDir string     // "guix-center/modules" when it exists, "" otherwise
	LoadPaths     []string   // repo-relative -L module directories (verified inside Root)
	Hosts         []RepoHost // selectable host entrypoints from guix-center/repo.scm
	ActiveHost    string     // selected host name from Hosts, "" when default
}

// Open detects the layout of root: guix-center/repo.scm (optional), then
// config.scm or system.scm, home.scm, channels.scm or channel.scm,
// channel.lock, modules/ and guix-center/modules/. A root with no system
// entry is ErrNotFound.
func Open(root string) (*Repo, error) { return openWithHost(root, "") }

// OpenWithHost opens root with a specific host selected from
// guix-center/repo.scm. An empty host chooses the manifest's default
// entry (or first host if no default entry is set). An unknown host
// returns ErrNotFound.
func OpenWithHost(root, host string) (*Repo, error) { return openWithHost(root, host) }

// Abs joins a path relative to the repository root.
func (r *Repo) Abs(rel string) string { return r.abs(rel) }

// Kind is what a collection holds.
type Kind string

const (
	Packages Kind = "packages" // (specifications->packages '("a" "b")) or a list of package lookups or variables
	Services Kind = "services" // (list (service …) (simple-service …) …), or (append …) of those
	// FileSystems is a list of (file-system …) records, or references to
	// such records. Literal entries expose editable fields. Entries expanded
	// from a map have no individual source node and are read-only.
	FileSystems Kind = "file-systems"
	// ModifyServices is a define whose value is one (modify-services …)
	// form: its clauses, not its entries, are the editable surface.
	ModifyServices Kind = "modify-services"
	Strings        Kind = "strings"  // (list "a" "b") or '("a" "b")
	Alist          Kind = "alist"    // (("k" . "v") …) or ((key . value) …): string or symbol keys, any value
	Users          Kind = "users"    // (user-account …) entries
	Channels       Kind = "channels" // (channel …) entries of the channels file
)

// Layer tells whether a thing belongs to the operating-system or to the
// home-environment; Shared is neither in particular.
type Layer string

const (
	System Layer = "system"
	Home   Layer = "home"
	Shared Layer = ""
)

// Group is a ";; 分类" comment inside a collection, with the items that
// follow it up to the next such comment.
type Group struct {
	Label string
	First int // index of the first item, inclusive
	Last  int // index after the last item
}

// ModifyServicesSpec is the model of one (modify-services BASE CLAUSE…)
// define: the base variable and its clauses in document order.
type ModifyServicesSpec struct {
	Base             string
	Clauses          []ModifyClause
	ImplicitServices []ImplicitService
}

// ModifyClause is one clause of a modify-services form: either a deletion
// of a service type from the base list, or a replacement of its
// configuration. Record is the replacement's plain (*-configuration …)
// constructor when it is one; then the clause's fields scan like a service
// entry's. Value is the replacement expression whatever its shape.
type ModifyClause struct {
	Kind     ModifyClauseKind
	TypeName string
	Node     *sexp.Node // 整个子句形式，恢复时删除它
	Value    *sexp.Node // 替换表达式的值节点
	Record   *sexp.Node // 普通记录构造器形状时的记录节点
}

// ModifyClauseKind distinguishes the two clause shapes of modify-services.
type ModifyClauseKind string

const (
	// ModifyDelete is a (delete TYPE) clause.
	ModifyDelete ModifyClauseKind = "delete"
	// ModifyReplace is a (TYPE config => VALUE) clause.
	ModifyReplace ModifyClauseKind = "replace"
)

// ImplicitService is one entry of a base services list (%base-services or
// %desktop-services) as the channel checkout statically spells it out.
// Note carries the annotations static parsing owes: "变量" for a module
// variable it does not expand, "条件分支: …" for an entry whose presence
// depends on the target architecture, "未解析形状" for anything else.
type ImplicitService struct {
	TypeName string
	Note     string
}

// ReplicaSpec describes a collection a define builds by mapping one
// template over an instance list, the (map (lambda …) …) loop:
//
//	(define %system-console-services
//	  (map (lambda (tty) (service kmscon-service-type …)) '("tty2" …)))
//
// The collection's Items are the instance names (tty2 …) and its Node is
// the instance list the edits land in, so RemoveItem and AddString edit
// that list with ordinary list semantics. Editing a template field
// applies to every instance, because all instances share the one body.
// A collection that is not built by such a loop has a nil Replica.
type ReplicaSpec struct {
	Var      string     // lambda 的形参名（tty）
	Template *sexp.Node // lambda 的体（service/file-system 形式）
	List     *sexp.Node // 实例清单节点（编辑落点）
}

// SourceExpression is one computed part of a service collection. Its bytes
// have a source location but it has no editable service index.
type SourceExpression struct {
	File         string
	Node         *sexp.Node
	CollectionID string // writable defining collection, when available
}

// Collection is a list one adds items to and removes them from.
type Collection struct {
	ID       string // stable: "<file>#<define>" or "<file>#<path with slashes>"
	Kind     Kind
	Layer    Layer
	File     string
	Define   string // the top-level define it belongs to, "" when it is a field
	Node     *sexp.Node
	Items    []sexp.Item  // Packages, Strings, Channels (as text), or a replica collection's instance names
	Pairs    []sexp.Pair  // Alist: string or symbol keys, values of any kind
	Services []*sexp.Node // Services
	// ServiceFiles is parallel to Services: the file each entry's bytes
	// live in. It differs from File when the collection shows an entry
	// through a symbol reference, as an environment (services …) list
	// merging %networking-services does. The interface uses it for the
	// file-domain classification, so an entry keeps the domain of the
	// file that defines it.
	ServiceFiles []string
	Expressions  []SourceExpression // unmodeled parts shown by this collection
	// ServiceConfigs is parallel to Services: the alist or string-list
	// configuration of an entry written without a configuration record, as
	// the environment variables service is. A nil entry has a record, no
	// configuration, or a shape the model cannot read; the page then shows
	// the source instead.
	ServiceConfigs []*ServiceConfig
	// ServiceCovered is parallel to Services for an assembly collection:
	// it reports whether entry i's bytes come from a define that is itself
	// a Services collection of the same file and name. A covered entry has
	// its own page, so the assembly's residual view drops it; an entry from
	// a mixed define (%system-udev-services) or written inline has no
	// collection of its own and stays in the residual. It is nil when the
	// collection is not a services assembly or the per-entry scan failed.
	ServiceCovered []bool
	Groups         []Group
	Title          string // descriptor title, else the doc comment's first line, else the define name
	Doc            string // the ";;;" comment above the define
	Channel        string // clustering level 1, the channel whose packages or services it holds, "" when mixed or unknown
	Category       string // clustering level 2, the category within the channel, "" when unknown
	Default        bool   // the descriptor names it the landing for additions of its kind
	Base           bool   // one of the four base collections (SPEC §6.4)
	Descriptor     string // id of the descriptor that described it, ""
	// Domain is the descriptor's explicit domain for this collection:
	// "network", "desktop" or "system", "" when the descriptor does not
	// name one. It is the highest-priority classification and wins over
	// the service type's channel schema and the collection file's name.
	Domain string

	// Inline reports that this is a module define an environment-level
	// (packages …) or (services …) collection already shows through a
	// symbol reference. The environment collection is the entry; the
	// interface hides the inline copy while that aggregate itself is
	// visible, and InlineAssembly makes the copy visible when the aggregate
	// is a hidden assembly.
	Inline bool
	// InlineAssembly reports that the environment collection that includes
	// this one is a hidden assembly (IsAssembly and AssemblyCovered). That
	// wiring collection is hidden, so the interface shows this inline copy
	// instead of hiding it; when a non-assembly environment, or an assembly
	// that stays visible, also includes it, this stays false and the copy
	// remains hidden behind the aggregate that does show it.
	InlineAssembly bool

	// IsAssembly reports that this collection is pure wiring: its value is
	// an append/list whose elements are all symbols, and every symbol that
	// resolves inside the repository names another collection define. An
	// unresolved symbol is an external collection list (%base-home-services)
	// and does not make the value a data list; a symbol resolving to a
	// package variable does. The environment's services/packages lists and
	// the module assembly defines are assemblies; %system-firmware is not,
	// because its symbols are package values. The interface hides a wiring
	// collection only when AssemblyCovered is true; otherwise hiding it
	// would drop entries whose define did not become a collection.
	IsAssembly bool

	// AssemblyCovered reports that every define this assembly includes
	// through a symbol reference has a collection of the same kind in the
	// model. Only then does hiding the assembly leave every entry reachable
	// on its own collection's page. A mixed define such as
	// %system-udev-services, which holds service forms next to
	// udev-rules-service values and therefore is not inferred as a
	// collection, makes its assembly uncovered: it stays visible (with its
	// members inline) so those entries keep a display place.
	AssemblyCovered bool

	// Modify describes a ModifyServices collection: the base variable and
	// the clauses of the (modify-services …) form. ImplicitServices is the
	// read-only enumeration of the base list's service types, parsed from
	// the channel checkout the lock file names; it is empty when the lock
	// or the checkout is missing or the file's shape is not plain data.
	Modify *ModifyServicesSpec

	// Replica describes a collection the define builds by mapping one
	// template over an instance list, as the loop of ReplicaSpec does.
	// Its Items are the instance names, its Node the instance list and
	// its Services stay empty. It is nil for an ordinary collection.
	Replica *ReplicaSpec

	// FileSystems lists the mount records of a FileSystems collection:
	// literal (file-system …) records plus those a statically expandable
	// (map …) over a literal list generates. Each entry carries display
	// values and, for a literal record, the editable fields of the record.
	FileSystems []FileSystemEntry

	// MachineSlices are the (append …) arguments of this collection that
	// read a machine archive key holding a list, as
	// (machine-required 'kernel-hardware-arguments) in the kernel
	// arguments. The items live in the archive, so the interface shows the
	// argument as a read-only segment and the collection's item edits skip
	// it. Load fills File, Found and Count from the archive.
	MachineSlices []MachineSlice

	// VarRefs marks the Items of a Packages collection that are package
	// variable references rather than specification strings: it is the
	// same length as Items, or nil when the collection has none. An entry
	// is a variable reference when its node is a symbol that either is not
	// shaped like a specification (a %-prefixed variable) or names a
	// define of the repository; a specification-shaped symbol no define
	// names is a channel package and stays false. The interface renders
	// these entries differently and sends them to the define's source
	// instead of the online catalog.
	VarRefs []bool

	// InheritedFrom names the parent record define (e.g. "%base-os") when
	// this collection is projected from an (inherit <sym>) chain rather
	// than written directly on the child environment.
	InheritedFrom string

	// foreign marks items this collection shows through a symbol
	// reference: their nodes belong to another define, so field and
	// toggle inference and the by-index edits skip them.
	foreign map[*sexp.Node]bool
	// linked names the defines this collection includes through symbol
	// references, in reference order and one entry per reference chain.
	linked []defineRef
}

// foreignNode reports whether n came into the collection through a
// symbol reference rather than being one of its direct elements.
func (c *Collection) foreignNode(n *sexp.Node) bool {
	return c != nil && c.foreign != nil && c.foreign[n]
}

// IsVarRef reports whether item i of a Packages collection is a package
// variable reference rather than a specification string.
func (c *Collection) IsVarRef(i int) bool {
	return c != nil && i >= 0 && i < len(c.VarRefs) && c.VarRefs[i]
}

// ServiceConfig returns the list-shaped configuration of service entry i,
// nil when the entry has a configuration record, no configuration, or a
// shape the model cannot read.
func (c *Collection) ServiceConfig(i int) *ServiceConfig {
	if c == nil || i < 0 || i >= len(c.ServiceConfigs) {
		return nil
	}
	return c.ServiceConfigs[i]
}

// ServiceConfigKind is how a service entry's configuration is written.
type ServiceConfigKind string

const (
	// ServicePairs is a quoted alist or an (append …) of quoted alists:
	// ("KEY" . "value") entries, possibly across several fragments.
	ServicePairs ServiceConfigKind = "pairs"
	// ServiceStrings is a quoted string list or an (append …) of them.
	ServiceStrings ServiceConfigKind = "strings"
	// ServiceFileMap is a list of (PATH TARGET) two-element entries,
	// (list PATH TARGET) constructors, or quasiquoted `(PATH ,TARGET)
	// entries, the shape of special-files-service-type, etc-service-type
	// and home-files-service-type.
	ServiceFileMap ServiceConfigKind = "filemap"
	// ServiceGuixExt is a (guix-extension …) record extending guix-service-type.
	ServiceGuixExt ServiceConfigKind = "guix-extension"
	// ServiceShepherdTimer is a list of (shepherd-timer …) entries.
	ServiceShepherdTimer ServiceConfigKind = "shepherd-timer"
	// ServiceHosts is a list of (host IP CANONICAL [ALIASES]) entries
	// extending hosts-service-type.
	ServiceHosts ServiceConfigKind = "hosts"
	// ServiceProfilePkgs is a list of packages extending profile-service-type
	// or home-profile-service-type.
	ServiceProfilePkgs ServiceConfigKind = "profile-packages"
	// ServiceUdevRules is an (udev-rules-service NAME RULES …) entry.
	ServiceUdevRules ServiceConfigKind = "udev-rules"
	// ServiceSpecialFile is an (extra-special-file PATH TARGET) entry.
	ServiceSpecialFile ServiceConfigKind = "special-file"
)

// HostEntry is one (host IP CANONICAL [ALIASES]) record inside a
// hosts-service-type extension.
type HostEntry struct {
	IP        string
	Canonical string
	Aliases   []string
	Node      *sexp.Node
}

// ShepherdTimerEntry is one (shepherd-timer …) form inside a shepherd
// extension list.
type ShepherdTimerEntry struct {
	Name     string
	Schedule string
	Command  string
	Doc      string
	Node     *sexp.Node
}

// GuixExtensionConfig is a parsed (guix-extension …) record.
type GuixExtensionConfig struct {
	SubstituteURLs []sexp.Item
	AuthorizedKeys []sexp.Item
	Channels       *sexp.Node
	Node           *sexp.Node
	URLList        *sexp.Node // editable list node for substitute-urls, nil when computed
	KeyList        *sexp.Node // editable list node for authorized-keys, nil when computed
}

// SpecialFileConfig is a parsed (extra-special-file PATH TARGET) entry.
type SpecialFileConfig struct {
	Path       string
	PathNode   *sexp.Node
	Target     string
	TargetNode *sexp.Node
}

// UdevRuleConfig is a parsed (udev-rules-service NAME RULES …) entry.
type UdevRuleConfig struct {
	Name     string
	RuleExpr string
	RuleNode *sexp.Node
	Groups   []string
}

// ServiceConfig is the structured configuration of a service entry that
// does not use a plain *-configuration record: alists, string lists,
// file maps, and common simple-service payloads. Pairs and Items are in
// document order across append fragments and each carries its AST node.
type ServiceConfig struct {
	Kind  ServiceConfigKind
	Pairs []sexp.Pair // ServicePairs and ServiceFileMap
	Items []sexp.Item // ServiceStrings and ServiceProfilePkgs
	// Fragments are the data-list nodes of the configuration fragments in
	// document order, the quote prefix removed. Elems runs parallel to Pairs
	// (or Items for ServiceStrings/ServiceProfilePkgs) and names each entry
	// element node itself.
	Fragments   []*sexp.Node
	Elems       []*sexp.Node
	Hosts       []HostEntry
	Timers      []ShepherdTimerEntry
	GuixExt     *GuixExtensionConfig
	SpecialFile *SpecialFileConfig
	UdevRule    *UdevRuleConfig
}

// ValueType is what a field's value is.
type ValueType string

const (
	Bool       ValueType = "bool"
	Int        ValueType = "int"
	String     ValueType = "string"
	Enum       ValueType = "enum"
	StringList ValueType = "string-list"
	SymbolList ValueType = "symbol-list" // (list a b) or '(a b), all symbols
)

// MachineRef is a field value that reads a key of the machine archive, as
// (machine-required 'host-name) does. The archive is the %machine alist of
// the selected machine file, so the field is a view of that one entry:
// editing the field edits the entry, every consumer of the key follows, and
// the machine stays described in one place.
//
// Load fills Value with the archive's current value and the fields below
// with what the interface needs to label and guard the row.
type MachineRef struct {
	// Key is the archive key, as host-name.
	Key string
	// Required reports a machine-required reference: a key the archive
	// does not hold is an error the field row shows, not an empty value.
	// A machine-ref key falls back to Default instead.
	Required bool
	// Default is the literal default argument of (machine-ref 'key
	// default), "" when the call has none. It applies while the archive
	// lacks the key and is never written back.
	Default string
	// File is the repository-relative path of the archive the key lives
	// in. The interface names it in the hint and diff summaries.
	File string
	// Found reports that the archive holds Key. A missing key is
	// read-only: adding keys is a structural change that stays in the
	// source.
	Found bool
	// Kind names the archive value's kind as the interface names alist
	// values: string, symbol, number, bool, list, quote. A list or quoted
	// value shows as an item count and is read-only, because replacing it
	// whole would drop the structure inside.
	Kind string
	// Count is the number of elements of a list or quoted value, 0 for
	// the other kinds.
	Count int
}

// FileSystemEntry is one (file-system …) record of a FileSystems
// collection. MountPoint, Device, Type and Options are display values; a
// computed value is kept as source text. ReadOnly marks a record generated
// by statically expanding a (map …) over a literal list: its fields belong
// to the template, so the interface shows them without editors. A literal
// record carries Fields and edits them with the ordinary field rules.
type FileSystemEntry struct {
	MountPoint string
	Device     string
	Type       string
	Options    string
	ReadOnly   bool
	Fields     []Field
	// Node is the literal (file-system …) record's byte range; nil on a
	// generated entry, which is read-only and cannot be removed here.
	Node *sexp.Node
}

// MachineSlice is one (append …) argument that reads a machine archive key
// holding a list, as (machine-required 'kernel-hardware-arguments) does in
// the kernel arguments. Its items are not part of the collection's Items:
// they live in the archive, so the interface renders the argument as a
// read-only segment and the by-index edits never touch it.
type MachineSlice struct {
	// Key is the archive key, as kernel-hardware-arguments.
	Key string
	// Required reports a machine-required reference: a missing key is a
	// warning on the segment instead of an empty list.
	Required bool
	// File is the repository-relative archive file, "" when the repository
	// has no machine archive.
	File string
	// Found reports that the archive holds Key.
	Found bool
	// Count is the number of items in the archive's list value; 0 when the
	// key is missing or the value is not a list.
	Count int
}

// Field is one value inside a define, addressed by the heads of the
// lists on the way to it.
type Field struct {
	ID         string
	File       string
	Path       []string // e.g. ["define", "%system", "host-name"], ["service", "openssh-service-type", "openssh-configuration", "password-authentication?"] or ["service", "adhoc-services", "shepherd-service[1]", "provision"]
	Node       *sexp.Node
	Type       ValueType
	Options    []string // Enum
	Value      string
	Title      string
	Doc        string
	Descriptor string

	// ServiceType is the type a service field's entry extends, as
	// "openssh-service-type". The config pages use it to place the field
	// on the network, desktop or system page. It is empty on an ordinary
	// field.
	ServiceType  string
	serviceEntry *sexp.Node

	// Append reports that the value is a list composed by (append …),
	// (cons …) or (cons* …). SetField refuses such a value, because
	// replacing it whole would drop the variables it composes;
	// ListInsert and ListRemove edit its elements instead.
	Append bool
	// Opaque reports that the value is a symbol the repository does not
	// define, or a form that computes its value (a call, a gexp), so the
	// model cannot tell its shape and the interface shows it as one
	// read-only value. SetField refuses such a field with
	// ErrUnsupportedShape. A kernel name is never opaque: it names a
	// package variable of the channel, which the interface offers as an
	// enum.
	Opaque bool
	// Ref reports that the value node is a bare symbol: in Scheme that is
	// a variable reference, not a literal, so writing a quoted string in
	// its place breaks the wiring. The interface shows the value read-only
	// with the snippet editor as its edit path. Quoted symbols are data,
	// not references, and stay editable as text.
	Ref bool
	// LoopVar reports that the value is the map lambda's parameter of a
	// replica collection, as (virtual-terminal tty) is. The value differs
	// per instance, so there is no single value to set: Load also marks
	// the field Opaque, and SetField and SetReplicaField refuse it with
	// ErrUnsupportedShape. Such a field is the only one the interface may
	// show as varying across the instances.
	LoopVar bool
	// CollectionRef is the id of the collection this field's value merely
	// references, as (firmware %system-firmware) does: the field and the
	// collection are two views of the same bytes, so the interface keeps
	// editing in the collection's own place and shows a link here instead.
	// It is empty when the value is not a bare reference to a collection.
	CollectionRef string

	// Anchors are the parts of an append-style value in document order:
	// one argument of (append …) each, or the leading elements of a
	// (cons …) or (cons* …) chain. Only an Editable anchor may be
	// edited; a variable such as %default-kernel-arguments and a nested
	// compound form stay read-only.
	Anchors []ListAnchor

	// Machine is the machine archive reference this field's value reads,
	// as host-name for (machine-required 'host-name), nil for an ordinary
	// field. A reference marks the field as a transparent view of the
	// archive: Value is the key's current value, and SetField writes that
	// pair of the archive file instead of the field's own bytes. The
	// reference itself never changes, so every consumer of the key follows
	// the one edit. A form that is not (machine-ref 'key) or
	// (machine-required 'key) leaves Machine nil and stays an ordinary
	// computed value.
	Machine *MachineRef
	// MachineRefsInComposite lists the machine archive keys a composite
	// value reads, in document order and without duplicates: the keys of
	// (machine-ref 'key) and (machine-required 'key) calls anywhere inside
	// the value, as (string-append "resume=" (machine-required 'swap-uuid))
	// does. It is empty when the value is not a machine reference at all or
	// is a whole-value reference (Machine covers that case). The interface
	// shows the keys as a read-only annotation and never edits them inline:
	// the value stays a computed form.
	MachineRefsInComposite []string
	// Argv is the program and arguments of a
	// #~(make-forkexec-constructor …) start value, nil for any other
	// field. Only a string literal argument is editable: the interface
	// rewrites its bytes inside the gexp and never adds or removes argv
	// elements.
	Argv *ForkexecArgv

	// InheritedFrom names the parent record define (e.g. "%base-os") when
	// this field is inherited through (operating-system (inherit …) …)
	// rather than written directly on the child environment. SetField
	// edits the base record; OverrideInheritedField inserts a child-local
	// override into InheritChildFile without modifying the base record.
	InheritedFrom    string
	InheritChildFile string
	InheritChildNode *sexp.Node
}

// ListAnchor is one part of an append-style field value.
type ListAnchor struct {
	Node     *sexp.Node   // the (list …) argument, the (specifications->packages '(…)) call or the chain form of (cons …)/(cons* …)
	Head     string       // "list", "specifications->packages", "cons", "cons*", or "" for another form
	Editable bool         // ListInsert and ListRemove may edit it: a plain (list …) or the quoted data list of a specifications call
	Items    []*sexp.Node // its elements: the (list …) elements, the quoted spec strings, or the chain's leading elements
	// Machine is set when the anchor is a (machine-ref 'key) or
	// (machine-required 'key) call the archive resolves to a list: the part
	// is read-only and the interface shows its size instead of items.
	Machine *MachineSlice
}

// Toggle is a line or an entry that is switched by commenting it out:
// a module variable in the entry's (append …), or a service entry.
type Toggle struct {
	ID         string
	File       string
	Title      string
	Target     string // the variable or the service type
	Node       *sexp.Node
	On         bool
	Descriptor string
	// ServiceType is the service type a service entry extends: the same
	// as Target for (service …), and the third element (the target type)
	// for (simple-service NAME TYPE …), whose Target is the instance
	// name. It is empty for a module variable. The config pages use it to
	// place the entry on the network, desktop or system page.
	ServiceType string
}

// Import is one (module …) inside a use-modules form.
type Import struct {
	Module []string // ("gnu services ssh")
	File   string
	Start  int
	End    int
}

// Channel is one (channel …) of the channels file.
type Channel struct {
	Name         string
	URL          string
	Branch       string
	Introduction string // the openpgp fingerprint, ""
	Node         *sexp.Node
}

// ChannelName reads the name of one (channel …) form: an explicit
// (name 'x) first, and a nameless declaration inheriting the default
// channels counts as guix. Model inference and the partial-update
// synthesis share this one recognition, so the two never drift apart.
func ChannelName(n *sexp.Node) string { return channelName(n) }

// File is a loaded file.
type File struct {
	Path    string
	Data    []byte
	SHA256  [32]byte
	Size    int64
	ModTime time.Time
	Src     *sexp.Source
}

// Issue is something wrong in the repository or a descriptor, shown to
// the user without stopping the rest.
type Issue struct {
	File    string
	Line    int
	Col     int
	Message string
}

// DescriptorScript is a tooling script declared by a module.scm descriptor
// (docs/SYSTEM-MODEL.md), tying a feature's scripts to its config board.
type DescriptorScript struct {
	ID         string
	Title      map[string]string
	Path       string // repo-relative path
	Doc        map[string]string
	Exists     bool
	Executable bool
}

// DescriptorSecret is a key or ciphertext material declared by a module.scm
// descriptor, letting a feature board show whether the secret is in place.
type DescriptorSecret struct {
	ID      string
	Title   map[string]string
	Path    string // repo-relative path, ~/... path, or absolute path
	Kind    string // "key", "ciphertext", "sops", or ""
	Doc     map[string]string
	Present bool
}

// Module is a loaded descriptor: a private module of the interface.
type Module struct {
	ID    string
	File  string
	Title map[string]string // language tag to title
	Group string
	Icon  string
	Order int
	Help  string // relative path of help.org, ""
	// AttachTo is where the descriptor's content renders: "section" for
	// its own sidebar board, "config" for one of the built-in config
	// pages. The interface routes a collection reference to the board a
	// section descriptor names, and to the config page a built-in one
	// names.
	AttachTo string
	Scripts  []DescriptorScript
	Secrets  []DescriptorSecret
}

// Model is everything the interface knows about a repository.
type Model struct {
	Repo           *Repo
	Files          map[string]*File
	LoadOrder      []string // the entry and the files it loads, in load order
	Collections    []Collection
	Fields         []Field
	Toggles        []Toggle
	Imports        []Import
	Channels       []Channel
	LockedChannels []guixstate.ChannelCommit // revisions read from the repository lock
	Modules        []Module
	Issues         []Issue
	// EmbeddedHome reports that the Home environments referenced by a system's
	// (service guix-home-service-type …) cover the standalone home entry
	// (or there is no standalone entry). A full apply skips the standalone
	// Home step; an explicit Home-only apply still uses Repo.HomeEntry.
	EmbeddedHome bool
	// DetectedLoadPaths lists repo-relative directories that resolved
	// local (define-module …) files during Load, merged with
	// Repo.LoadPaths when building guix -L flags.
	DetectedLoadPaths []string

	// defines indexes the top-level (define NAME VALUE) forms of the
	// loaded files in load order, for Resolve.
	defines map[string][]defineSite
	// symbols indexes all top-level definitions (variable, procedure, syntax)
	// and reverse references across loaded files.
	symbols *symbolIndex
}

// Load reads the entry, the files it loads, the channels file and the
// descriptors, then infers collections, fields and toggles. Files it
// cannot parse are reported in Issues and left out.
func Load(repo *Repo) (*Model, error) { return loadWithCache(repo, nil, nil) }

// LoadWithCache reloads repo while reusing unchanged parsed files from prev
// (matching size and mtime) and adopting pre-parsed files from preloaded.
func LoadWithCache(repo *Repo, prev, preloaded map[string]*File) (*Model, error) {
	return loadWithCache(repo, prev, preloaded)
}

// Resolve looks up a symbol's defining value node across the repository.
// 返回 nil 表示本仓库内无定义（外部符号或未定义）。
//
// A define in file wins over one in another file; among defines of the
// same symbol the last in the model's load order wins. A symbol a use-modules form brings in
// is outside the repository and stays unresolved.
func (m *Model) Resolve(file, symbol string) *sexp.Node { return m.resolve(file, symbol) }

// Reread reloads the whole repository, rebuilding the load graph and all
// source positions before replacing the model.
func (m *Model) Reread() error { return m.reread() }

// Collection returns the collection of id, or ErrNotFound.
func (m *Model) Collection(id string) (*Collection, error) { return m.collection(id) }

// EnsureBaseCollections makes sure the four base collections exist
// (system packages, system services, home packages, home services, the
// home ones when the repository has a home layer), creating a module
// file and a line in the entry's (append …) for each that is missing.
func (m *Model) EnsureBaseCollections() ([]Change, error) { return m.ensureBaseCollections() }

// AddPackage appends a Package Spec to a Packages collection: to the
// quoted data list of its (specifications->packages '(…)) anchor when the
// collection has one, otherwise to its list of package variables. The spec
// is validated (a name with an optional @version and :output, no spaces or
// control characters) and rendered the way the collection writes its
// entries: as a quoted string in a specifications anchor, as a bare symbol
// in a variable list.
func (m *Model) AddPackage(collID, spec string) ([]Change, error) {
	return m.addPackage(collID, spec)
}

// AddString appends a string to a Strings collection, or an instance
// name to a replica collection's instance list: the new name joins the
// list the (map …) loop walks, so one more instance is generated.
func (m *Model) AddString(collID, s string) ([]Change, error) { return m.addString(collID, s) }

// RemoveModifyDelete deletes one (delete TYPE) clause of a modify-services
// define: the type returns to the implicit base list. It refuses a
// replacement clause with ErrUnsupportedShape, because dropping a
// configuration is not restoring anything.
func (m *Model) RemoveModifyDelete(collID string, clause int) ([]Change, error) {
	return m.removeModifyDelete(collID, clause)
}

// RemoveItem takes the item at index i out of a Packages, Strings,
// Services or Users collection, or an instance name out of a replica
// collection's instance list.
func (m *Model) RemoveItem(collID string, i int) ([]Change, error) {
	return m.removeItem(collID, i)
}

// ItemDoc is the documentation block above one entry of a collection,
// "" when there is none. See SetItemDoc for the parsing rule.
func (m *Model) ItemDoc(collID string, index int) string {
	return m.itemDoc(collID, index)
}

// SetItemDoc rewrites the comment block directly above one entry of the
// collection: the contiguous lines starting with ";;" above the entry's
// form, inside whatever list the entry lives in. lines is one entry per
// comment line; an empty slice removes the block. Entries whose bytes
// live in a referenced define of another file fail closed.
func (m *Model) SetItemDoc(collID string, index int, lines []string) ([]Change, error) {
	return m.setItemDoc(collID, index, lines)
}

// SortItems reorders the items of a services or packages collection
// within their groups: banner comments pin the boundaries and never move,
// each item travels with its documentation comment block. kind selects
// the key (name or introduction time); times carries one unix-seconds
// entry per item for SortByTime (0 = unknown, sorting last ascending).
// Other kinds fail closed, as do collections whose items span several
// lists or live in referenced defines of other files.
func (m *Model) SortItems(collID string, kind SortKeyKind, descending bool, times []int64) ([]Change, error) {
	return m.sortItems(collID, kind, descending, times)
}

// SetCollectionDoc rewrites the ;; comment block above the collection's
// define to exactly two lines: the title, then the body. An empty body
// drops the second line; empty title and body remove the block. Both
// must be single lines. The collection must have a define of its own:
// a residual assembly view is ErrUnsupportedShape.
func (m *Model) SetCollectionDoc(collID, title, body string) ([]Change, error) {
	return m.setCollectionDoc(collID, title, body)
}

// ListSet rewrites the item-th element of the anchor-th part of an
// append-style field value to text: one balanced Scheme form, validated
// like ListInsert's items. An anchor out of range or one that is not
// editable is ErrUnsupportedShape; an item out of range is ErrNotFound.
func (m *Model) ListSet(fieldID string, anchor, item int, text string) ([]Change, error) {
	return m.listSet(fieldID, anchor, item, text)
}

// CollectionSetItem rewrites item i of a Strings or Packages collection.
// String items are rewritten as strings (text is the content, quoting is
// restored); symbol items are rewritten as their literal text, validated
// as exactly one Scheme form. Foreign items (bytes in a referenced module
// define) are ErrUnsupportedShape: edit them in their own collection.
func (m *Model) CollectionSetItem(collID string, i int, text string) ([]Change, error) {
	return m.collectionSetItem(collID, i, text)
}

// CollectionMoveItem moves item i of a Strings or Packages collection to
// index to. Only items of one parent list reorder; moves across list
// boundaries are ErrUnsupportedShape because group and assembly argument
// order is load-bearing.
func (m *Model) CollectionMoveItem(collID string, i, to int) ([]Change, error) {
	return m.collectionMoveItem(collID, i, to)
}

// ListMove moves the item-th element of the anchor-th part to position
// to, keeping the relative order of the rest. Only a plain (list …)
// anchor supports reordering; a specifications or cons-chain anchor is
// ErrUnsupportedShape. to is clamped into range; moving onto the same
// position is a no-op.
func (m *Model) ListMove(fieldID string, anchor, item, to int) ([]Change, error) {
	return m.listMove(fieldID, anchor, item, to)
}

// ServiceRef identifies one entry of a Services collection by the
// collection id and its index in Services (the same index the pages use).
type ServiceRef struct {
	CollectionID string
	Index        int
}

// MoveServices moves the selected service entries into the target define:
// each entry's exact bytes leave its source list, the target define is
// reused or created at the end of targetFile as
// (define NAME (append (list))), and the entries are inserted in the
// target collection. When the environment's services field references a
// source define, the target define is added to that reference as well, so
// the moved entries stay reachable from the environment; a target already
// in the reference chain is left alone. Source entries without a define
// (environment-level collections) and entries reached through a symbol
// reference are ErrUnsupportedShape. The returned Changes are whole-file
// edits for the ordinary write path; reload the model to observe the
// move. An empty selection or a target define that exists in another file
// is ErrValidation.
func (m *Model) MoveServices(items []ServiceRef, targetFile, targetDefine string) ([]Change, error) {
	return m.moveServices(items, targetFile, targetDefine)
}

// RenameDefine renames the top-level define oldName in file to newName and
// rewrites every reference to it across the repository's .scm files,
// including the environment assembly lists and the descriptor entries
// (define 'oldName) under guix-center/modules. The target define must start
// at column 0, the layout discipline; an indented one is
// ErrUnsupportedShape. References are found through the model's symbol
// resolver, so a same-named let/lambda binding stays untouched. Quoted data,
// quasiquote data and the bare symbols of a gexp template are data or
// build-time bindings and stay untouched; only a gexp's #$ ungexp names a
// host variable. Comments are prose and only counted, never rewritten. A
// missing define, a duplicate new name or an invalid symbol is
// ErrValidation/ErrNotFound. Other .scm files that cannot be read or parsed
// are skipped so one unrelated broken file cannot block the rename; see
// RenameDefineReport. The returned Changes are whole-file edits for the
// ordinary write path; reload the model to observe the rename.
func (m *Model) RenameDefine(file, oldName, newName string) ([]Change, error) {
	report, err := m.renameDefine(file, oldName, newName)
	return report.Changes, err
}

// RenameSkipped is one .scm file a rename could not read or parse. The
// rename continues past it, so the caller can show the file and the reason
// instead of losing the whole operation.
type RenameSkipped struct {
	File   string
	Reason string
}

// RenameReport is what a define rename rewrote and what it left alone: the
// whole-file changes, the files skipped as unreadable or malformed,
// References, the number of symbol occurrences rewritten (the define's own
// name included), and Comments, the comment mentions still spelling the old
// name. Comments are prose the interface does not edit; the count lets a
// page remind the author to update them.
type RenameReport struct {
	Changes    []Change
	Skipped    []RenameSkipped
	References int
	Comments   int
}

// RenameDefineReport is RenameDefine with the skipped files and counts.
func (m *Model) RenameDefineReport(file, oldName, newName string) (RenameReport, error) {
	return m.renameDefine(file, oldName, newName)
}

// AddService appends (service NAME-service-type) to a Services collection
// and adds (use-modules (MODULE…)) to the header of that collection's
// file when the module is not imported there yet, creating the
// use-modules form when the file has none. With needsConfig the entry is
// (service NAME-service-type (NAME-configuration)) so the user fills it.
// MODULE is the catalog's space-separated module path.
func (m *Model) AddService(collID, module, name string, needsConfig bool) ([]Change, error) {
	return m.addServiceWithConfigType(collID, module, name, "", needsConfig)
}

// AddServiceWithConfigType is AddService with an explicit configuration
// record constructor name (for example from channeldb.Service.ConfigType).
// When name already ends with "-service-type", it is used verbatim instead
// of appending a duplicate suffix.
func (m *Model) AddServiceWithConfigType(collID, module, name, configType string, needsConfig bool) ([]Change, error) {
	return m.addServiceWithConfigType(collID, module, name, configType, needsConfig)
}

// ServiceFields returns the inferred fields owned by this exact service
// entry, including fields reached through references to its collection.
func (m *Model) ServiceFields(entry *sexp.Node) []Field {
	var fields []Field
	if entry != nil {
		for _, f := range m.Fields {
			if f.serviceEntry == entry {
				fields = append(fields, f)
			}
		}
	}
	return fields
}

// SetToggle comments a toggle out or back in.
func (m *Model) SetToggle(id string, on bool) ([]Change, error) { return m.setToggle(id, on) }

// SetField replaces a field's value: a quoted string, a boolean, an
// integer, an enum member or a list of strings or of symbols, each
// checked against Type and Options. A value built by (append …),
// (cons …) or (cons* …) is ErrUnsupportedShape, because replacing it
// whole would drop the variables it composes; ListInsert and ListRemove
// edit one element of it instead.
func (m *Model) SetField(id, value string) ([]Change, error) { return m.setField(id, value) }

// ListInsert inserts item (a Scheme form in source text, e.g. "\"quiet\""
// or "(service x …)") into the anchor-th part of an append-style field
// value. For (append …) anchor 0 is the first argument in document order,
// and only a plain (list …) argument or the quoted data list of a
// (specifications->packages '(…)) argument takes an item; a specifications
// item goes before the closing parenthesis of its quoted list. For
// (cons* …) the one anchor is the chain before its tail. The item goes
// before the list's closing parenthesis, following the indentation of the
// elements already there; a one-line (list "a") grows as
// (list "a" "b"). An anchor out of range or one that cannot take an item
// is ErrUnsupportedShape; an item that is not one balanced Scheme form is
// ErrValidation.
func (m *Model) ListInsert(fieldID string, anchor int, item string) ([]Change, error) {
	return m.listInsert(fieldID, anchor, item)
}

// ListRemove removes the item-th element of the anchor-th part of an
// append-style field value. Removing the last element of a (list …)
// leaves (list); removing an element of a (cons* …) chain rewrites just
// that element, and removing the only leading element of a (cons …) or
// (cons* …) chain replaces the chain by its tail. An anchor out of range
// or one that cannot lose an element is ErrUnsupportedShape; an item out
// of range is ErrNotFound.
func (m *Model) ListRemove(fieldID string, anchor, item int) ([]Change, error) {
	return m.listRemove(fieldID, anchor, item)
}

// SetForkexecArg replaces one string argument of a field whose value is a
// #~(make-forkexec-constructor …) start. index addresses Args; the program
// (index -1) is never edited. A string literal is written back as a quoted
// string; an interpolation, a file-append/local-file reference and a start
// of another shape are ErrUnsupportedShape. The change source is the start
// field's id.
func (m *Model) SetForkexecArg(fieldID string, index int, value string) ([]Change, error) {
	return m.setForkexecArg(fieldID, index, value)
}

// SetReplicaField sets one field of the template a replica collection
// maps over its instance list, so every instance gets the new value.
// configType is the head of the template's configuration record
// (kmscon-configuration) and field the record field (font-size); value
// is Scheme source, checked against the existing field's type the way
// SetServiceField checks it. A field that carries the loop variable, a
// value built by a call or by (append …), and a collection that is not
// a replica are ErrUnsupportedShape; a field the template lacks is
// ErrNotFound. The change source is
// "<file>#replica/<define>/<config-type>/<field>", the field id Load
// gives the template field.
func (m *Model) SetReplicaField(collID, configType, field, value string) ([]Change, error) {
	return m.setReplicaField(collID, configType, field, value)
}

// SetServiceField sets one field of one service entry: when the entry
// already has the field its value is replaced; when the configuration
// record exists but lacks the field the (name value) pair is inserted
// with the record's indentation; when the entry is (service X-type)
// without a record, the record (X-configuration (name value)) is added
// as the entry's last element. value is Scheme source (a boolean, a
// number, a string or a symbol, not a plain string for SetField) and is
// checked against the existing field's type; a field that does not exist
// yet accepts any single form. A symbol-list field also takes the bare
// symbol names of its elements, one per line or comma separated, which
// become (list …). Empty values are ErrValidation and an entry that is
// not (service TYPE) or (service TYPE (CONFIG …)) is
// ErrUnsupportedShape.
//
// A (simple-service name shepherd-service-type (list (shepherd-service
// …) …)) entry is edited through its shepherd-service records: the field
// list is the fixed shape of Guix's shepherd-service record, configType
// is ShepherdServiceRecordType and the field is set in the record it
// names. A simple-service entry without such a record, a field outside
// the record's shape and a read-only value are ErrUnsupportedShape.
//
// The change source is the field id
// "<file>#service/<instance>/<config-type>/<field>". <instance> is the
// service type with an occurrence suffix (the second (service TYPE …) of
// a file is TYPE[1], the first keeps the bare type), or the name symbol
// of a (simple-service …) entry. <config-type> is the head of the
// entry's configuration record, or ShepherdServiceRecordType when the
// entry registers shepherd-service records as its extension data; when
// one entry registers several of them the n-th record of the entry is
// shepherd-service[n], the first keeps the bare head. Load gives Field
// ids the same way.
//
// A shepherd-service field value that is a gexp, a call form or a bare
// symbol stays read-only: SetServiceField and SetField refuse it with
// ErrUnsupportedShape. The editable kinds are booleans, integers, the
// documentation string and the symbol lists provision and requirement.
func (m *Model) SetServiceField(collID string, index int, configType, field, value string) ([]Change, error) {
	return m.setServiceField(collID, index, configType, field, value)
}

// SetPair changes the key or the value of an Alist item. The written text
// keeps the kind the pair already has: a string value stays quoted, a
// symbol, number or boolean stays a bare atom, a string key stays quoted
// and a symbol key stays bare. The written value must parse as that same
// kind, else the call is ErrValidation; a nested list or quoted value,
// and a value whose type would change, is ErrUnsupportedShape (edit the
// file instead). An empty key keeps the current key. SetPair refuses a
// key that would duplicate another.
func (m *Model) SetPair(collID string, i int, key, value string) ([]Change, error) {
	return m.setPair(collID, i, key, value)
}

// ServiceConfigSource returns the source text of the configuration
// arguments of a service entry, "" when it has none. The page shows it
// when the model cannot parse the configuration shape.
func (m *Model) ServiceConfigSource(collID string, index int) (string, error) {
	return m.serviceConfigSource(collID, index)
}

// SetServiceConfigPair sets the value (or the key) of one pair of a service
// entry's alist configuration. pair numbers the entries across every append
// fragment, so a pair of the second quoted list edits the bytes of that
// list. The write keeps the kind the pair already has, as SetPair does: a
// string value stays quoted, a symbol, number or boolean stays a bare atom.
// A computed value (an unquote, a call form) and a nested list are
// ErrUnsupportedShape. An empty key keeps the current key; a key that would
// duplicate another pair, in any fragment, is ErrValidation. An entry whose
// configuration is not an alist is ErrUnsupportedShape, an index out of
// range is ErrNotFound, and a foreign entry edits its owning define.
func (m *Model) SetServiceConfigPair(collID string, index, pair int, key, value string) ([]Change, error) {
	return m.setServiceConfigPair(collID, index, pair, key, value)
}

// SetServiceConfigString sets one item of a service entry's string-list
// configuration, numbering items across every append fragment. The write
// keeps the item's kind: a string stays quoted, a scalar atom stays bare, a
// computed value (an unquote, a call form) is ErrUnsupportedShape. An entry
// whose configuration is not a string list is ErrUnsupportedShape and an
// index out of range is ErrNotFound.
func (m *Model) SetServiceConfigString(collID string, index, item int, value string) ([]Change, error) {
	return m.setServiceConfigString(collID, index, item, value)
}

// ReplaceSnippet replaces the whole source of a collection's define, the
// doc comment block above it included, with text. text must parse as exactly
// one top-level define whose name is the collection's define name; anything
// else is ErrValidation, so a rename or a broken shape never reaches disk.
// The change goes through the same whole-file Change pipeline as every other
// edit; the file's balance and sha256 are checked when it is written. A
// collection without a define is ErrUnsupportedShape.
//
// collID is a collection id or "file#define" naming any other top-level
// define of a managed file (a package variable, a helper, %system); the
// define must be unique in its file.
func (m *Model) ReplaceSnippet(collID, text string) ([]Change, error) {
	return m.replaceSnippet(collID, text)
}

// ReplaceFieldSnippet replaces one field's value byte range with text:
// the text must parse as exactly one form, a scalar field keeps its type
// (a boolean replaced by a string is a slip, not an edit), an opaque field
// accepts any single form. Composite (append/cons/cons*) values, loop
// variables and machine-reference views are ErrUnsupportedShape: they have
// their own editing paths. The change goes through the whole-file Change
// pipeline like every other edit.
func (m *Model) ReplaceFieldSnippet(fieldID, text string) ([]Change, error) {
	return m.replaceFieldSnippet(fieldID, text)
}

// DefineLocation locates a top-level define, collection, or field in a
// repository file.
// Line and EndLine are 1-based inclusive line numbers; Start and End are byte
// offsets of the form itself, End exclusive: a define's doc comment block
// sits above Line, a field's node is its value.
type DefineLocation struct {
	File    string
	Define  string // the define's name, "" for a field or a collection without a define
	Line    int
	EndLine int
	Start   int
	End     int
}

// FileDefines lists every top-level define in relPath in source order with
// 1-based lines. A file the model did not load, or could not parse, has none.
func (m *Model) FileDefines(relPath string) []DefineLocation {
	return m.fileDefines(relPath)
}

// LocateDefine searches managed files for a top-level (define name ...) or
// (define-public name ...). Later files of the load order and later forms
// win, as they do in Resolve, so the location is the define in effect.
func (m *Model) LocateDefine(name string) (DefineLocation, bool) {
	return m.locateDefine(name)
}

// LocateCollection returns the source file and 1-based line span of a
// collection's define, of the node a collection without a define shows, or
// of the "file#define" target a snippet edit addresses.
func (m *Model) LocateCollection(collID string) (DefineLocation, bool) {
	return m.locateCollection(collID)
}

// LocateField returns the source file and 1-based line span of a field's
// value node.
func (m *Model) LocateField(fieldID string) (DefineLocation, bool) {
	return m.locateField(fieldID)
}

// AddFileSystem inserts a minimal (file-system …) record at the collection's
// editable anchor. The user can then edit its device and mount point.
func (m *Model) AddFileSystem(collID string) ([]Change, error) {
	return m.addFileSystem(collID)
}

// AddForkexecArg appends a string after the last argument or the program.
func (m *Model) AddForkexecArg(fieldID, value string) ([]Change, error) {
	return m.addForkexecArg(fieldID, value)
}

// RemoveForkexecArg removes the indexed argument, including a reference.
func (m *Model) RemoveForkexecArg(fieldID string, index int) ([]Change, error) {
	return m.removeForkexecArg(fieldID, index)
}

// AddPair appends ("key" . "value") to an Alist collection.
func (m *Model) AddPair(collID, key, value string) ([]Change, error) {
	return m.addPair(collID, key, value)
}

// RegisterCollections appends one entry per registration to the target
// manual's collections list, as minimal byte insertions grouped into one
// Change per module file. A collection already described by a manual, a
// kind outside the descriptor vocabulary, or a collection with no define
// fails the whole batch before any byte moves. Title lands as
// (title (zh-CN …)) following the manuals' convention; Domain is for
// services entries only.
func (m *Model) RegisterCollections(regs []Registration) ([]Change, error) {
	return m.registerCollections(regs)
}

// AddServiceConfigPair appends a minimal entry to a ServiceFileMap or
// ServicePairs service configuration; the user edits both cells in place
// afterwards. RemoveServiceConfigPair removes the entry at pair.
// ReplaceServiceConfigPairValue replaces one entry's value byte range with
// text that must parse as exactly one form.
func (m *Model) AddServiceConfigPair(collID string, index int) ([]Change, error) {
	return m.addServiceConfigPair(collID, index)
}

func (m *Model) RemoveServiceConfigPair(collID string, index, pair int) ([]Change, error) {
	return m.removeServiceConfigPair(collID, index, pair)
}

func (m *Model) ReplaceServiceConfigPairValue(collID string, index, pair int, text string) ([]Change, error) {
	return m.replaceServiceConfigPairValue(collID, index, pair, text)
}

// AddServiceConfigString appends an item to a ServiceStrings or
// ServiceProfilePkgs service configuration.
func (m *Model) AddServiceConfigString(collID string, index int, value string) ([]Change, error) {
	return m.addServiceConfigString(collID, index, value)
}

// RemoveServiceConfigString removes item from a ServiceStrings or
// ServiceProfilePkgs service configuration.
func (m *Model) RemoveServiceConfigString(collID string, index, item int) ([]Change, error) {
	return m.removeServiceConfigString(collID, index, item)
}

// ServiceEntrySource returns the verbatim Scheme source of a single service
// entry (resolved through ServiceOwner).
func (m *Model) ServiceEntrySource(collID string, index int) (string, error) {
	return m.serviceEntrySource(collID, index)
}

// ReplaceServiceEntrySnippet replaces only the byte range of service entry
// index with text. text must parse as exactly one balanced Scheme form.
func (m *Model) ReplaceServiceEntrySnippet(collID string, index int, text string) ([]Change, error) {
	return m.replaceServiceEntrySnippet(collID, index, text)
}

// AddServiceHost appends a (host IP CANONICAL [ALIASES]) entry to a
// ServiceHosts service configuration.
func (m *Model) AddServiceHost(collID string, index int, ip, canonical string, aliases []string) ([]Change, error) {
	return m.addServiceHost(collID, index, ip, canonical, aliases)
}

// RemoveServiceHost removes hostIndex from a ServiceHosts service configuration.
func (m *Model) RemoveServiceHost(collID string, index, hostIndex int) ([]Change, error) {
	return m.removeServiceHost(collID, index, hostIndex)
}

// AddGuixSubstituteURL appends url to the substitute-urls list of a
// ServiceGuixExt service configuration.
func (m *Model) AddGuixSubstituteURL(collID string, index int, url string) ([]Change, error) {
	return m.addGuixSubstituteURL(collID, index, url)
}

// RemoveGuixSubstituteURL removes urlIndex from the substitute-urls list of a
// ServiceGuixExt service configuration.
func (m *Model) RemoveGuixSubstituteURL(collID string, index, urlIndex int) ([]Change, error) {
	return m.removeGuixSubstituteURL(collID, index, urlIndex)
}

// SetSpecialFilePath replaces the destination path of a ServiceSpecialFile
// (extra-special-file PATH TARGET) entry.
func (m *Model) SetSpecialFilePath(collID string, index int, path string) ([]Change, error) {
	return m.setSpecialFilePath(collID, index, path)
}

// AddShepherdServiceRecord appends a new minimal (shepherd-service …) record
// to an existing shepherd simple-service entry whose value is a (list …).
func (m *Model) AddShepherdServiceRecord(collID string, index int, provision string) ([]Change, error) {
	return m.addShepherdServiceRecord(collID, index, provision)
}

// FreeSymbols returns deduplicated, source-ordered free (unbound, non-quoted)
// symbol names appearing in a Scheme snippet. Useful for missing use-modules
// diagnostics before applying a snippet edit.
func FreeSymbols(text string) []string {
	return freeSymbols(text)
}

// EnsureFileModules ensures each space-separated Guile module path in modules
// is imported near the top of file (preserving existing import ordering and
// deduplicating). Returns nil changes when every module is already imported.
func (m *Model) EnsureFileModules(file string, modules []string) ([]Change, error) {
	return m.ensureFileModules(file, modules)
}

// SymbolKind classifies a Scheme symbol binding known to the repository model.
type SymbolKind string

const (
	SymbolVariable  SymbolKind = "variable"
	SymbolProcedure SymbolKind = "procedure"
	SymbolSyntax    SymbolKind = "syntax"
	SymbolLocal     SymbolKind = "local"
)

// SymbolInfo describes a top-level define or enclosing let/let* local binding.
type SymbolInfo struct {
	Name       string
	Kind       SymbolKind
	File       string
	Line       int
	EndLine    int
	Start      int
	End        int
	Snippet    string   // verbatim define (with leading doc comments) or local binding source
	Params     []string // parameter names for procedure defines
	LocalScope string   // enclosing top-level define name for local bindings
}

// SymbolRef is one non-defining reference site of a symbol in a managed file.
type SymbolRef struct {
	File    string
	Line    int
	Col     int
	Start   int
	End     int
	Context string // enclosing top-level define name, or ""
}

// LookupSymbol resolves a top-level variable, procedure or syntax define.
// A define in file wins over other files; otherwise the last define in
// LoadOrder wins.
func (m *Model) LookupSymbol(file, name string) (SymbolInfo, bool) {
	return m.lookupSymbol(file, name)
}

// SymbolReferences returns every reference site of name across managed files
// in LoadOrder and source order.
func (m *Model) SymbolReferences(name string) []SymbolRef {
	return m.symbolReferences(name)
}

// LocalBindingsAt returns all enclosing let/let*/letrec bindings visible at
// byte offset in file, ordered from innermost scope outward.
func (m *Model) LocalBindingsAt(file string, offset int) []SymbolInfo {
	return m.localBindingsAt(file, offset)
}

// SymbolsInNode extracts every symbol referenced inside n (including unquoted
// and gexp-unquoted #$sym forms) that resolves to a local enclosing binding in
// file or a top-level repository define, deduplicated in source order.
func (m *Model) SymbolsInNode(file string, n *sexp.Node) []SymbolInfo {
	return m.symbolsInNode(file, n)
}

// ReplaceLocalBinding replaces one enclosing let/let* binding form (NAME EXPR)
// at [start:end] in file with text, preserving the binding name.
func (m *Model) ReplaceLocalBinding(file string, start, end int, text string) ([]Change, error) {
	return m.replaceLocalBinding(file, start, end, text)
}

// AssetKind classifies an external file, script or inline file form referenced
// by a Scheme expression.
type AssetKind string

const (
	AssetLocalFile    AssetKind = "local-file"
	AssetPlainFile    AssetKind = "plain-file"
	AssetProgramFile  AssetKind = "program-file"
	AssetComputedFile AssetKind = "computed-file"
)

// AssetRef describes a file, script or inline file expression referenced by
// Scheme source.
type AssetRef struct {
	Kind        AssetKind
	SourceFile  string     // .scm file containing the reference
	Line        int        // 1-based line in SourceFile
	TargetPath  string     // repo-relative path for local-file / %repo-file
	Exists      bool       // true when TargetPath exists inside repo root
	IsDir       bool       // true when TargetPath is a directory
	Executable  bool       // true when TargetPath has any execute bit or is a program-file
	Name        string     // logical name (plain-file/program-file name or basename)
	InlineText  string     // unquoted content for literal plain-file
	ContentNode *sexp.Node // string literal node for plain-file editing
	Node        *sexp.Node // the asset form itself
	Resolved    bool       // false when the path is computed and cannot be folded statically
}

// ExtractAssets returns all external file, script and inline file references
// reachable from n in file, following local let bindings and top-level
// repository defines up to two hops.
func (m *Model) ExtractAssets(file string, n *sexp.Node) []AssetRef {
	return m.extractAssets(file, n)
}

// ServiceAssets returns all asset references owned by service entry index in
// collID (resolved through ServiceOwner).
func (m *Model) ServiceAssets(collID string, index int) []AssetRef {
	return m.serviceAssets(collID, index)
}

// SetPlainFileContent replaces the literal string body at [nodeStart:nodeEnd]
// inside a (plain-file NAME CONTENT) form in file.
func (m *Model) SetPlainFileContent(file string, nodeStart, nodeEnd int, content string) ([]Change, error) {
	return m.setPlainFileContent(file, nodeStart, nodeEnd, content)
}

// MissingAssets returns every statically resolved local-file or %repo-file
// asset reference across loaded files whose target file does not exist on disk.
func (m *Model) MissingAssets() []AssetRef {
	return m.missingAssets()
}

// SimpleServiceKind selects one of the 7 scenario-based simple-service
// templates supported by PlanSimpleService.
type SimpleServiceKind string

const (
	SimpleFileMap      SimpleServiceKind = "file-map"
	SimpleEnvVars      SimpleServiceKind = "env-vars"
	SimpleShepherd     SimpleServiceKind = "shepherd"
	SimpleUdev         SimpleServiceKind = "udev"
	SimpleActivation   SimpleServiceKind = "activation"
	SimpleGuixMirror   SimpleServiceKind = "guix-mirror"
	SimpleHostsSpecial SimpleServiceKind = "hosts-special"
)

// SimpleServiceSpec carries user inputs for one scenario-based complex service
// creation wizard entry.
type SimpleServiceSpec struct {
	Kind        SimpleServiceKind
	Layer       Layer  // System or Home
	Name        string // simple-service instance name or udev/provision name
	Description string // optional ;; comment placed above the inserted entry

	// SimpleFileMap
	FileTarget  string // destination path ("etc/foo.conf" or "foo/config.ini")
	FileScope   string // "etc" | "home-xdg" | "home-files"
	FileInline  bool   // true => (plain-file ...), false => (local-file ...)
	FileSource  string // repo-relative path for local-file
	FileContent string // initial text for plain-file or created repo asset
	CreateAsset bool   // request creating FileSource in repo

	// SimpleEnvVars
	EnvKey   string
	EnvValue string

	// SimpleShepherd
	ShepherdTimer bool     // false => shepherd-service, true => shepherd-timer
	Provision     string   // daemon/timer provision symbol (defaults to Name)
	Requirement   []string // e.g. ["networking"] or ["dbus"]
	Command       string   // executable / command line when CreateScript is false
	Schedule      string   // calendar-event or cron schedule when ShepherdTimer
	CreateScript  bool     // generate an executable script under ScriptPath
	ScriptPath    string   // repo-relative script path (defaults to files/scripts/<Name>)
	ScriptContent string   // optional custom script body

	// SimpleUdev
	UdevUsePackage bool     // true => (simple-service NAME udev-service-type (list PKG))
	UdevRuleExpr   string   // package symbol (UdevUsePackage) or rule text / expression
	UdevRuleFile   string   // rule filename (e.g. "99-device.rules") for inline (udev-rule ...)
	UdevGroups     []string // optional #:groups

	// SimpleActivation
	ActivationBody string // Scheme body placed inside (with-imported-modules '((guix build utils)) #~(begin ...))

	// SimpleGuixMirror
	MirrorURLs []string
	PublicKey  string // optional Ed25519 public key s-exp text

	// SimpleHostsSpecial
	SpecialFile   bool // false => hosts-service-type, true => extra-special-file
	HostIP        string
	HostCanonical string
	HostAliases   []string
	SpecialPath   string // destination path for extra-special-file
	SpecialTarget string // target expression or repo-relative path when CreateAsset
}

// ScaffoldFile is a non-Scheme companion file (script or config file) that a
// template requests alongside a Scheme edit.
type ScaffoldFile struct {
	Path       string
	Data       []byte
	Executable bool
}

// SimpleServicePlan is the deterministic preview and change set produced by
// PlanSimpleService.
type SimpleServicePlan struct {
	Changes []Change
	Files   []ScaffoldFile
	Entry   string   // rendered S-exp for UI preview
	Modules []string // space-separated Guile modules ensured
}

// PlanSimpleService deterministically builds a scenario-based simple-service
// (or udev-rules-service / extra-special-file) edit, including required
// use-modules imports and optional companion script/config scaffold files.
func (m *Model) PlanSimpleService(collID string, spec SimpleServiceSpec) (SimpleServicePlan, error) {
	return m.planSimpleService(collID, spec)
}

// FindEnvVarsService locates an existing environment-variables simple-service
// entry on layer so the wizard can append new key/value pairs into it instead
// of creating a duplicate service.
func (m *Model) FindEnvVarsService(layer Layer) (collID string, index int, ok bool) {
	return m.findEnvVarsService(layer)
}

// FileAppendParts reads the shape of a (file-append BASE SUB …) form:
// the base expression's source text and the sub path strings in order.
// A node of any other shape, or a sub that is not a string, fails.
func FileAppendParts(n *sexp.Node) (base string, subs []string, ok bool) {
	return fileAppendParts(n)
}

// AddChannel inserts the subscription snippet of a channel into the
// channels file's list, before its closing parenthesis.
func (m *Model) AddChannel(snippet string) ([]Change, error) { return m.addChannel(snippet) }

// RemoveChannel deletes the (channel …) declaration of name from the
// channels file: a minimal byte removal, not a re-serialization.
func (m *Model) RemoveChannel(name string) ([]Change, error) { return m.removeChannel(name) }

// HasChannel reports whether the channels file declares name.
func (m *Model) HasChannel(name string) bool { return m.hasChannel(name) }

// LandingOption is a place an addition may go.
type LandingOption struct {
	CollectionID string
	Title        string
	Layer        Layer
	Channel      string
	Category     string
}

// Landing is the choice offered when something is added: the existing
// collections of that kind, the one suggested first, and the name of a
// new collection to offer when none fits.
type Landing struct {
	Options   []LandingOption
	Suggested int            // index into Options, -1 when a new collection is suggested
	New       *LandingOption // proposed collection when no existing destination matches
}

// SuggestLanding ranks the collections of kind for something from the
// catalog's module path (space separated, as "gnu packages games"): by
// the descriptor's defaults, then by matching the path's last segments
// against each collection's Category, Title, Groups' labels and file
// name, then by the built-in table of Guix module categories. Packages
// default to the Home layer when the repository has one, services to
// Home or System by whether the module starts with "gnu home".
func (m *Model) SuggestLanding(kind Kind, module string) (Landing, error) {
	return m.suggestLanding(kind, module)
}

// CreateCollection makes a new module file modules/<packages|services>/
// <channel>/<category>.scm holding the collection's define with an empty
// list and a ";;;" title comment, with the use-modules header for the
// module when kind is Services, and adds the entry's (load …) line for
// it. It returns every change and the collection's id: the first change
// is the new file, the rest are the files that reference it.
func (m *Model) CreateCollection(layer Layer, kind Kind, channel, category, title, module string) ([]Change, string, error) {
	return m.createCollectionChanges(layer, kind, channel, category, title, module, "")
}

// AddCatalogItem plans one addition to a chosen landing. A proposal with
// no collection ID creates and attaches the populated module in the same edit.
func (m *Model) AddCatalogItem(kind Kind, to LandingOption, module, name string, needsConfig bool) ([]Change, error) {
	return m.addCatalogItem(kind, to, module, name, needsConfig)
}

// Change is a whole file before and after an edit, with a sentence for
// the interface.
type Change struct {
	File    string // relative path, or a new path
	Old     []byte // nil for a new file
	New     []byte
	Summary string
	Source  string // the collection, field or toggle id
}

// Write writes changes to the repository: it checks that each existing
// file still has the sha256 it had when loaded, balances every .scm it
// writes, writes a temporary file in the same directory and renames it
// over the target. On ErrChangedExternally nothing has been written.
func Write(repo *Repo, changes []Change, expected map[string][32]byte) error {
	_, err := writeChangesFiles(repo, changes, expected)
	return err
}

// WriteFiles behaves like Write and returns the parsed File objects for the
// written .scm files so callers can feed them straight into LoadWithCache.
func WriteFiles(repo *Repo, changes []Change, expected map[string][32]byte) (map[string]*File, error) {
	return writeChangesFiles(repo, changes, expected)
}

// LoadDescriptors reads the module.scm files of dir, in name order.
func LoadDescriptors(dir string) ([]Module, error) { return loadDescriptorModules(dir) }

// OverrideInheritedField writes a child-local (fieldName value) entry into
// the child (operating-system (inherit …) …) record that inherits fieldID,
// leaving the base record untouched. Returns ErrUnsupportedShape if fieldID
// is not inherited or cannot be formatted safely.
func (m *Model) OverrideInheritedField(fieldID, value string) ([]Change, error) {
	return m.overrideInheritedField(fieldID, value)
}
