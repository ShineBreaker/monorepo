// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package buildtree

import (
	"path/filepath"
	"time"
)

// Status is one node's state in the build.
type Status string

const (
	Pending     Status = "pending"
	Downloading Status = "downloading"
	Building    Status = "building"
	Done        Status = "done"
	Failed      Status = "failed"
)

// StateBuild and StateDownload are the active jobs of a state event.
// The Guile runner emits them after every build event that changed the
// active set, carrying the phase and completion its status updater
// computed from the build log.
type StateBuild struct {
	DRV     string `json:"drv"`
	Phase   string `json:"phase,omitempty"`
	Percent int    `json:"percent"`
}

type StateDownload struct {
	Item        string `json:"item"`
	URI         string `json:"uri,omitempty"`
	Size        int64  `json:"size,omitempty"`
	Transferred int64  `json:"transferred,omitempty"`
}

// Event is one line of the runner's JSON protocol. The runner translates
// Guix's build traces (build-started, build-succeeded, build-failed,
// download-started, substituter-succeeded, …) into these; State carries
// the current active builds and downloads.
type Event struct {
	Event       string          `json:"event"`
	DRV         string          `json:"drv,omitempty"`
	Item        string          `json:"item,omitempty"`
	URI         string          `json:"uri,omitempty"`
	Size        int64           `json:"size,omitempty"`
	Transferred int64           `json:"transferred,omitempty"`
	System      string          `json:"system,omitempty"`
	Log         string          `json:"log,omitempty"`
	PID         int             `json:"pid,omitempty"`
	Host        string          `json:"host,omitempty"`
	Builds      []StateBuild    `json:"builds,omitempty"`
	Downloads   []StateDownload `json:"downloads,omitempty"`
}

// NodeView is one immutable node of a snapshot.
type NodeView struct {
	ID          string
	Name        string
	Outputs     []string
	Inputs      []string
	Status      Status
	Phase       string
	Percent     int
	Progress    float64 // 0..1 for downloads
	Size        int64
	Transferred int64
	URI         string
	System      string
	LogFile     string
	Host        string
	Error       string
	Synthetic   bool
}

// Summary counts the nodes of a snapshot by state.
type Summary struct {
	Total       int
	Pending     int
	Downloading int
	Building    int
	Done        int
	Failed      int
	Size        int64
	Transferred int64
}

// Snapshot is an immutable view of the build progress. Consumers may
// hold it across goroutines; Tracker never mutates a published snapshot.
type Snapshot struct {
	Roots      []string
	Nodes      map[string]NodeView
	Summary    Summary
	Started    time.Time
	Updated    time.Time
	Elapsed    time.Duration
	Done       bool
	Err        string
	FinishedAt time.Time
}

// Node returns the view of one node, if present.
func (s *Snapshot) Node(id string) (NodeView, bool) {
	if s == nil {
		return NodeView{}, false
	}
	n, ok := s.Nodes[id]
	return n, ok
}

// Tracker folds runner events into snapshots. The zero value is not
// usable; NewTracker returns one ready for a plan.
type Tracker struct {
	plan      *Plan
	nodes     map[string]*nodeState
	roots     []string
	extraRoot []string
	started   time.Time
	updated   time.Time
	done      bool
	errMsg    string
	finished  time.Time
	now       func() time.Time
}

type nodeState struct {
	NodeView
}

// NewTracker starts a tracker over plan. plan may be nil or have no
// nodes: the resulting snapshot is a valid empty build.
func NewTracker(plan *Plan) *Tracker {
	t := &Tracker{
		plan:  plan,
		nodes: map[string]*nodeState{},
		now:   time.Now,
	}
	t.started = t.now()
	t.updated = t.started
	if plan != nil {
		for id, n := range plan.Nodes {
			t.nodes[id] = &nodeState{NodeView{
				ID:      id,
				Name:    n.Name,
				Outputs: append([]string(nil), n.Outputs...),
				Inputs:  append([]string(nil), n.Inputs...),
				Status:  Pending,
				Percent: -1,
			}}
		}
		t.roots = append([]string(nil), plan.Roots...)
	}
	return t
}

// Plan returns the plan the tracker was built from.
func (t *Tracker) Plan() *Plan { return t.plan }

func (t *Tracker) itemNode(item string) (*nodeState, bool) {
	if t.plan != nil {
		if id, ok := t.plan.Items[item]; ok {
			if n, ok := t.nodes[id]; ok {
				return n, false
			}
		}
	}
	if n, ok := t.nodes[item]; ok {
		return n, false
	}
	if item == "" {
		return nil, false
	}
	n := &nodeState{NodeView{
		ID:        item,
		Name:      DisplayName(item),
		Outputs:   []string{item},
		Status:    Pending,
		Percent:   -1,
		Synthetic: true,
	}}
	t.nodes[item] = n
	t.extraRoot = append(t.extraRoot, item)
	return n, true
}

func (t *Tracker) ensureBuild(drv string) *nodeState {
	if n, ok := t.nodes[drv]; ok {
		n.Synthetic = false
		return n
	}
	n := &nodeState{NodeView{
		ID:      drv,
		Name:    DisplayName(drv),
		Status:  Pending,
		Percent: -1,
	}}
	t.nodes[drv] = n
	t.extraRoot = append(t.extraRoot, drv)
	return n
}

// cleanLog 是事件报的构建日志路径：daemon 把它拼成
// /var/log/guix/drvs/6a//….drv.gz，重复的分隔符去掉；空串原样。
func cleanLog(path string) string {
	if path == "" {
		return ""
	}
	return filepath.Clean(path)
}

// Apply folds one event into the tracker and returns a fresh snapshot
// when anything visible changed.
func (t *Tracker) Apply(ev Event) (*Snapshot, bool) {
	changed := false
	mark := func() { changed = true }
	switch ev.Event {
	case "build-started":
		n := t.ensureBuild(ev.DRV)
		n.Status = Building
		n.System = ev.System
		n.LogFile = cleanLog(ev.Log)
		n.Error = ""
		if n.Percent < 0 {
			n.Percent = 0
		}
		mark()
	case "build-succeeded":
		n := t.ensureBuild(ev.DRV)
		n.Status = Done
		n.Phase = ""
		n.Percent = 100
		mark()
	case "build-failed":
		n := t.ensureBuild(ev.DRV)
		n.Status = Failed
		n.Error = "构建失败"
		// 运行器在失败时也给出日志路径（derivation-log-file）：daemon
		// 没在 build-started 里报路径的，失败节点由此拿到它。
		if ev.Log != "" {
			n.LogFile = cleanLog(ev.Log)
		}
		mark()
	case "build-remote":
		n := t.ensureBuild(ev.DRV)
		n.Status = Building
		n.Host = ev.Host
		mark()
	case "download-started", "substituter-started":
		n, created := t.itemNode(ev.Item)
		if n == nil {
			break
		}
		if n.Status != Done {
			n.Status = Downloading
			n.Error = ""
		}
		n.Synthetic = n.Synthetic && created
		if ev.Size > 0 {
			n.Size = ev.Size
		}
		n.URI = ev.URI
		mark()
	case "download-progress":
		n, _ := t.itemNode(ev.Item)
		if n == nil {
			break
		}
		if ev.Size > 0 {
			n.Size = ev.Size
		}
		if ev.Transferred > 0 {
			n.Transferred = ev.Transferred
		}
		n.URI = ev.URI
		mark()
	case "download-succeeded", "substituter-succeeded":
		n, _ := t.itemNode(ev.Item)
		if n == nil {
			break
		}
		n.Status = Done
		n.Phase = ""
		if n.Size > 0 {
			n.Transferred = n.Size
		}
		mark()
	case "substituter-failed":
		n, _ := t.itemNode(ev.Item)
		if n == nil {
			break
		}
		if n.Status == Downloading {
			n.Status = Pending
		}
		mark()
	case "state":
		for _, b := range ev.Builds {
			n := t.ensureBuild(b.DRV)
			if n.Status != Done && n.Status != Failed {
				if n.Status != Building {
					mark()
				}
				n.Status = Building
			}
			if n.Phase != b.Phase || n.Percent != b.Percent {
				mark()
			}
			n.Phase = b.Phase
			if b.Percent >= 0 {
				n.Percent = b.Percent
			}
		}
		for _, d := range ev.Downloads {
			n, _ := t.itemNode(d.Item)
			if n == nil {
				continue
			}
			if n.Status != Done && n.Status != Failed {
				if n.Status != Downloading {
					mark()
				}
				n.Status = Downloading
			}
			if d.Size > 0 {
				n.Size = d.Size
			}
			if d.Transferred > 0 {
				n.Transferred = d.Transferred
			}
			if d.URI != "" {
				n.URI = d.URI
			}
		}
	}
	if !changed {
		return nil, false
	}
	t.updated = t.now()
	return t.snapshot(), true
}

// Restart 把上一趟未完成的节点重置回 Pending 并清空阶段、进度与错误，
// 供自动重试刷新构建树；已完成的节点保留 Done，它们的输出已在 store 里。
// 返回重置后的快照与是否有改动。
func (t *Tracker) Restart() (*Snapshot, bool) {
	changed := false
	for _, n := range t.nodes {
		if n.Status == Done {
			continue
		}
		n.Status = Pending
		n.Phase = ""
		n.Percent = -1
		n.Progress = 0
		n.Size = 0
		n.Transferred = 0
		n.URI = ""
		n.System = ""
		n.Host = ""
		n.Error = ""
		changed = true
	}
	if !changed {
		return t.Snapshot(), false
	}
	t.updated = t.now()
	return t.snapshot(), true
}

// Finish seals the snapshot with the final outcome.
func (t *Tracker) Finish(err error) *Snapshot {
	t.done = true
	if err != nil {
		t.errMsg = err.Error()
	}
	t.finished = t.now()
	t.updated = t.finished
	return t.snapshot()
}

// Snapshot returns the current state without changing it.
func (t *Tracker) Snapshot() *Snapshot { return t.snapshot() }

func (t *Tracker) snapshot() *Snapshot {
	snap := &Snapshot{
		Nodes:   make(map[string]NodeView, len(t.nodes)),
		Started: t.started,
		Updated: t.updated,
		Done:    t.done,
		Err:     t.errMsg,
		Elapsed: t.updated.Sub(t.started),
	}
	if !t.finished.IsZero() {
		snap.FinishedAt = t.finished
		snap.Elapsed = t.finished.Sub(t.started)
	}
	roots := append([]string(nil), t.roots...)
	for _, id := range t.extraRoot {
		dup := false
		for _, r := range roots {
			if r == id {
				dup = true
				break
			}
		}
		if !dup {
			roots = append(roots, id)
		}
	}
	snap.Roots = roots
	for id, n := range t.nodes {
		view := n.NodeView
		if view.Status == Downloading || view.Size > 0 {
			if view.Size > 0 {
				p := float64(view.Transferred) / float64(view.Size)
				if p < 0 {
					p = 0
				}
				if p > 1 {
					p = 1
				}
				view.Progress = p
			}
			snap.Summary.Size += view.Size
			snap.Summary.Transferred += view.Transferred
		}
		switch view.Status {
		case Pending:
			snap.Summary.Pending++
		case Downloading:
			snap.Summary.Downloading++
		case Building:
			snap.Summary.Building++
		case Done:
			snap.Summary.Done++
		case Failed:
			snap.Summary.Failed++
		}
		snap.Summary.Total++
		snap.Nodes[id] = view
	}
	return snap
}
