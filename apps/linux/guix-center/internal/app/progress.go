// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"fmt"
	"io"
	"net/url"
	"path"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/internal/deploy"
)

// StageStatus 描述作业阶段或子项的当前状态。
type StageStatus uint8

const (
	StagePending StageStatus = iota
	StageRunning
	StageDone
	StageFailed
	StageSkipped
)

// JobStage 是图形化进度条中的一个逻辑步骤节点。
type JobStage struct {
	ID       string
	Label    string
	Status   StageStatus
	Detail   string
	Progress float64 // [0, 1]，小于 0 表示不确定进度
	Duration time.Duration
}

// JobItem 是当前阶段下的可视化子任务项（例如同步中的频道、构建或下载项）。
type JobItem struct {
	ID       string
	Kind     string // "channel", "package", "download", "generation", "generic"
	Label    string
	Meta     string // 短提交哈希、来源域名、版本号或大小等次级信息
	Status   StageStatus
	Detail   string
	Progress float64 // [0, 1]，小于 0 表示不确定进度
}

// JobProgress 是作业的不可变图形化进度快照，供界面以步骤流、进度条和
// 子项卡片直接呈现，无需暴露任何原始终端文本。
type JobProgress struct {
	Kind     string // "deploy", "channels", "gc", "rollback", "prune", "index", "locate", "git", "plugin", "service", "generic"
	Summary  string
	Percent  float64 // 整体进度 [0, 1]，小于 0 表示不确定进度
	Stages   []JobStage
	Items    []JobItem
	Metric   string
	ErrorMsg string

	gcDeleted    int
	pruneDeleted int
}

// Clone 返回深拷贝快照，保证跨 goroutine 读取安全。
func (p *JobProgress) Clone() *JobProgress {
	if p == nil {
		return nil
	}
	cp := *p
	cp.Stages = slices.Clone(p.Stages)
	cp.Items = slices.Clone(p.Items)
	return &cp
}

func newJobProgress(kind, summary string, stages ...JobStage) *JobProgress {
	p := &JobProgress{
		Kind:    kind,
		Summary: summary,
		Percent: -1,
		Stages:  stages,
	}
	for i := range p.Stages {
		if p.Stages[i].Progress == 0 && p.Stages[i].Status != StageDone {
			p.Stages[i].Progress = -1
		}
	}
	p.recomputePercent()
	return p
}

func stageDef(id, label string) JobStage {
	return JobStage{ID: id, Label: label, Status: StagePending, Progress: -1}
}

func deployStagesFor(privileged bool, steps []deploy.Step) []JobStage {
	stages := make([]JobStage, 0, len(steps)+1)
	if privileged {
		stages = append(stages, stageDef("auth", "验证权限"))
	}
	for _, st := range steps {
		stages = append(stages, stageDef(string(st), deployStageLabel(st)))
	}
	return stages
}

func deployStageLabel(st deploy.Step) string {
	switch st {
	case deploy.Check:
		return "检查配置"
	case deploy.DryRun:
		return "预演校验"
	case deploy.Build:
		return "预构建"
	case deploy.Home:
		return "应用 Home"
	case deploy.System:
		return "激活系统"
	default:
		return string(st)
	}
}

func (p *JobProgress) stageIndex(id string) int {
	for i := range p.Stages {
		if p.Stages[i].ID == id {
			return i
		}
	}
	return -1
}

func (p *JobProgress) activeStageIndex() int {
	for i := range p.Stages {
		if p.Stages[i].Status == StageRunning {
			return i
		}
	}
	return -1
}

func (p *JobProgress) startStage(id, summary string) {
	if p == nil {
		return
	}
	idx := p.stageIndex(id)
	if idx >= 0 {
		for i := 0; i < idx; i++ {
			if p.Stages[i].Status == StageRunning || p.Stages[i].Status == StagePending {
				p.Stages[i].Status = StageDone
				if p.Stages[i].Progress < 0 {
					p.Stages[i].Progress = 1
				}
			}
		}
		p.Stages[idx].Status = StageRunning
		if p.Stages[idx].Progress < 0 {
			p.Stages[idx].Progress = -1
		}
	}
	if summary != "" {
		p.Summary = summary
	} else if idx >= 0 {
		p.Summary = "正在" + p.Stages[idx].Label + "…"
	}
	p.recomputePercent()
}

func (p *JobProgress) finishStage(id string, status StageStatus, detail string, dur time.Duration) {
	if p == nil {
		return
	}
	idx := p.stageIndex(id)
	if idx < 0 {
		idx = p.activeStageIndex()
	}
	if idx >= 0 {
		p.Stages[idx].Status = status
		if detail != "" {
			p.Stages[idx].Detail = detail
		}
		if dur > 0 {
			p.Stages[idx].Duration = dur
		}
		if status == StageDone {
			p.Stages[idx].Progress = 1
		}
	}
	p.recomputePercent()
}

func (p *JobProgress) upsertItem(item JobItem) {
	if p == nil || item.ID == "" {
		return
	}
	for i := range p.Items {
		if p.Items[i].ID == item.ID {
			if item.Kind != "" {
				p.Items[i].Kind = item.Kind
			}
			if item.Label != "" {
				p.Items[i].Label = item.Label
			}
			if item.Meta != "" {
				p.Items[i].Meta = item.Meta
			}
			if item.Detail != "" {
				p.Items[i].Detail = item.Detail
			}
			p.Items[i].Status = item.Status
			if item.Progress >= 0 || p.Items[i].Progress == 0 {
				p.Items[i].Progress = item.Progress
			}
			p.recomputePercent()
			return
		}
	}
	if item.Progress == 0 && item.Status != StageDone {
		item.Progress = -1
	}
	p.Items = append(p.Items, item)
	p.recomputePercent()
}

func (p *JobProgress) markRunningItemsDone(kind, detail string) {
	if p == nil {
		return
	}
	changed := false
	for i := range p.Items {
		if (kind == "" || p.Items[i].Kind == kind) && p.Items[i].Status == StageRunning {
			p.Items[i].Status = StageDone
			p.Items[i].Progress = 1
			if detail != "" {
				p.Items[i].Detail = detail
			}
			changed = true
		}
	}
	if changed {
		p.recomputePercent()
	}
}

func (p *JobProgress) recomputePercent() {
	if p == nil {
		return
	}
	n := len(p.Stages)
	if n == 0 {
		if len(p.Items) == 0 {
			return
		}
		done := 0
		var sum float64
		for _, it := range p.Items {
			switch it.Status {
			case StageDone, StageSkipped:
				done++
				sum += 1
			case StageRunning:
				if it.Progress > 0 {
					sum += it.Progress
				}
			}
		}
		if done > 0 || sum > 0 {
			p.Percent = clamp01(sum / float64(len(p.Items)))
		} else {
			p.Percent = -1
		}
		return
	}
	var total, activeFrac float64
	hasDeterminate := false
	for _, st := range p.Stages {
		switch st.Status {
		case StageDone, StageSkipped:
			total += 1
			hasDeterminate = true
		case StageRunning:
			if st.Progress >= 0 {
				activeFrac = clamp01(st.Progress)
				hasDeterminate = true
			}
		}
	}
	if !hasDeterminate {
		p.Percent = -1
		return
	}
	p.Percent = clamp01((total + activeFrac) / float64(n))
}

func (p *JobProgress) applyTree(snap *buildtree.Snapshot) {
	if p == nil || snap == nil {
		return
	}
	sm := snap.Summary
	total := sm.Pending + sm.Downloading + sm.Building + sm.Done + sm.Failed
	if total <= 0 {
		if snap.Done && snap.Err == "" {
			p.Summary = "组件已就绪，无需额外构建"
		} else if !snap.Done {
			p.Summary = "正在计算待构建组件清单…"
		}
		return
	}
	// 计算细粒度构建比例：已完成计 1，下载与编译中的节点按自身进度贡献比例。
	var weighted float64
	for _, n := range snap.Nodes {
		switch n.Status {
		case buildtree.Done:
			weighted += 1
		case buildtree.Downloading:
			if n.Progress > 0 {
				weighted += clamp01(n.Progress)
			}
		case buildtree.Building:
			if n.Percent > 0 {
				weighted += clamp01(float64(n.Percent) / 100.0)
			}
		}
	}
	frac := clamp01(weighted / float64(total))
	if idx := p.activeStageIndex(); idx >= 0 {
		p.Stages[idx].Progress = frac
		p.Stages[idx].Detail = fmt.Sprintf("%d/%d", sm.Done, total)
	}
	p.Metric = fmt.Sprintf("已完成 %d / %d", sm.Done, total)
	switch {
	case snap.Done && snap.Err != "":
		p.Summary = fmt.Sprintf("构建遇到错误（%d 项失败）", max(sm.Failed, 1))
	case snap.Done:
		p.Summary = fmt.Sprintf("全部 %d 个组件已构建完成", total)
	case sm.Building > 0 && sm.Downloading > 0:
		p.Summary = fmt.Sprintf("正在构建 %d 项、下载 %d 项（已完成 %d/%d）", sm.Building, sm.Downloading, sm.Done, total)
	case sm.Building > 0:
		p.Summary = fmt.Sprintf("正在构建 %d 个组件（已完成 %d/%d）", sm.Building, sm.Done, total)
	case sm.Downloading > 0:
		p.Summary = fmt.Sprintf("正在下载 %d 个预编译包（已完成 %d/%d）", sm.Downloading, sm.Done, total)
	default:
		p.Summary = fmt.Sprintf("正在准备构建队列（共 %d 项）", total)
	}
	p.recomputePercent()
}

func (p *JobProgress) finishJob(state string, err error) {
	if p == nil {
		return
	}
	switch state {
	case "done":
		for i := range p.Stages {
			if p.Stages[i].Status == StagePending || p.Stages[i].Status == StageRunning {
				p.Stages[i].Status = StageDone
				p.Stages[i].Progress = 1
			}
		}
		for i := range p.Items {
			if p.Items[i].Status == StagePending || p.Items[i].Status == StageRunning {
				p.Items[i].Status = StageDone
				p.Items[i].Progress = 1
			}
		}
		p.Percent = 1
		if p.Summary == "" || strings.HasPrefix(p.Summary, "正在") {
			p.Summary = defaultDoneSummary(p)
		}
	case "cancelled":
		if idx := p.activeStageIndex(); idx >= 0 {
			p.Stages[idx].Status = StageFailed
			p.Stages[idx].Detail = "已取消"
		}
		p.Summary = "操作已取消"
	case "failed":
		if idx := p.activeStageIndex(); idx >= 0 {
			p.Stages[idx].Status = StageFailed
			p.Stages[idx].Detail = "失败"
		} else if len(p.Stages) > 0 {
			for i := range p.Stages {
				if p.Stages[i].Status == StagePending {
					p.Stages[i].Status = StageFailed
					p.Stages[i].Detail = "失败"
					break
				}
			}
		}
		if err != nil {
			p.ErrorMsg = cleanUserError(err.Error())
		}
		if p.ErrorMsg != "" {
			p.Summary = p.ErrorMsg
		} else {
			p.Summary = "操作未能完成"
		}
	}
}

func defaultDoneSummary(p *JobProgress) string {
	switch p.Kind {
	case "channels":
		if n := countItemsByKind(p.Items, "channel"); n > 0 {
			return fmt.Sprintf("已更新 %d 个频道并同步锁定版本", n)
		}
		return "频道更新并锁定完成"
	case "deploy":
		return "系统配置已成功部署"
	case "gc":
		if p.Metric != "" {
			return "垃圾回收完成，" + p.Metric
		}
		return "存储垃圾回收完成"
	case "rollback":
		return "已成功切换到目标世代"
	case "prune":
		if p.Metric != "" {
			return "旧世代清理完成（" + p.Metric + "）"
		}
		return "旧世代清理完成"
	case "index":
		return "本地频道索引已更新"
	case "locate":
		return "文件检索数据库已更新"
	case "git":
		return "配置改动已提交到仓库"
	case "service":
		return "服务操作已执行完成"
	case "plugin":
		return "插件动作执行完成"
	default:
		return "操作已完成"
	}
}

func countItemsByKind(items []JobItem, kind string) int {
	n := 0
	for _, it := range items {
		if it.Kind == kind {
			n++
		}
	}
	return n
}

// --- Guix / Git 常见输出行的语义翻译器 ---

var (
	reUpdatingChannel  = regexp.MustCompile(`Updating channel '([^']+)' from Git repository at '([^']+)'`)
	reAuthChannel      = regexp.MustCompile(`Authenticating channel '([^']+)'`)
	reBuildingDrv      = regexp.MustCompile(`^building /gnu/store/[a-z0-9]{32}-(.+)\.drv\.\.\.`)
	reSubstitutingItem = regexp.MustCompile(`^substituting /gnu/store/[a-z0-9]{32}-(.+)\.\.\.`)
	reDownloadingURL   = regexp.MustCompile(`^downloading from (https?://\S+)`)
	rePercent          = regexp.MustCompile(`(\d{1,3}(?:\.\d+)?)%`)
	reSystemSwitch     = regexp.MustCompile(`making '/var/guix/profiles/system-(\d+)-link' the current system`)
	reFreedSpace       = regexp.MustCompile(`([0-9]+(?:\.[0-9]+)?\s*[KMGT]?i?B)\s+freed`)
	reFreedPrefix      = regexp.MustCompile(`(?i)freed\s+([0-9]+(?:\.[0-9]+)?\s*[KMGT]?i?B)`)
	reRetryLine        = regexp.MustCompile(`第\s*(\d+)/(\d+)\s*次重试`)
)

// ingestLine 解析一条清洗后的命令输出，把常见 Guix/Git 终端进度实时翻译为
// 结构化的图形化阶段、子项与人话摘要，避免界面直接暴露原始终端行。
func (p *JobProgress) ingestLine(raw string) {
	if p == nil {
		return
	}
	line := strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(raw), "! "))
	if line == "" {
		return
	}
	switch {
	case strings.Contains(line, "Updating channel '"):
		if m := reUpdatingChannel.FindStringSubmatch(line); len(m) == 3 {
			name, host := m[1], hostOfURL(m[2])
			// 串行 pull/time-machine 开始拉下一个频道意味着上一个已完成拉取。
			for i := range p.Items {
				if p.Items[i].Kind == "channel" && p.Items[i].ID != "ch:"+name && p.Items[i].Status == StageRunning && p.Items[i].Detail == "拉取最新提交" {
					p.Items[i].Status = StageDone
					p.Items[i].Progress = 1
					p.Items[i].Detail = "已同步"
				}
			}
			p.upsertItem(JobItem{
				ID:       "ch:" + name,
				Kind:     "channel",
				Label:    name,
				Meta:     host,
				Status:   StageRunning,
				Detail:   "拉取最新提交",
				Progress: -1,
			})
			p.Summary = "正在同步频道 " + name + "…"
		}
	case strings.Contains(line, "Authenticating channel '"):
		if m := reAuthChannel.FindStringSubmatch(line); len(m) == 2 {
			name := m[1]
			p.upsertItem(JobItem{
				ID:       "ch:" + name,
				Kind:     "channel",
				Label:    name,
				Status:   StageRunning,
				Detail:   "验证提交签名",
				Progress: -1,
			})
			p.Summary = "正在验证频道 " + name + " 的提交签名…"
		}
	case strings.HasPrefix(line, "Building from these channels:"):
		p.markRunningItemsDone("channel", "已同步")
		if p.stageIndex("pull-build") >= 0 {
			p.startStage("pull-build", "正在构建新频道环境…")
		} else {
			p.Summary = "频道同步完成，正在求值环境…"
		}
	case strings.HasPrefix(line, "computing Git checkout"):
		p.Summary = "正在检出频道源码…"
	case strings.HasPrefix(line, "building /gnu/store/"):
		if m := reBuildingDrv.FindStringSubmatch(line); len(m) == 2 {
			name := m[1]
			p.markRunningItemsDone("package", "已完成")
			p.upsertItem(JobItem{
				ID:       "pkg:" + name,
				Kind:     "package",
				Label:    name,
				Status:   StageRunning,
				Detail:   "正在构建",
				Progress: -1,
			})
			p.Summary = "正在构建 " + name + "…"
		}
	case strings.HasPrefix(line, "substituting /gnu/store/"):
		if m := reSubstitutingItem.FindStringSubmatch(line); len(m) == 2 {
			name := m[1]
			p.markRunningItemsDone("download", "已下载")
			p.upsertItem(JobItem{
				ID:       "dl:" + name,
				Kind:     "download",
				Label:    name,
				Status:   StageRunning,
				Detail:   "正在下载预编译包",
				Progress: -1,
			})
			p.Summary = "正在下载 " + name + "…"
		}
	case strings.HasPrefix(line, "downloading from "):
		if m := reDownloadingURL.FindStringSubmatch(line); len(m) == 2 {
			host := hostOfURL(m[1])
			p.Summary = "正在从镜像站 " + host + " 下载替代品…"
		}
	case rePercent.MatchString(line) && (strings.Contains(line, "KiB/s") || strings.Contains(line, "MiB/s") || strings.Contains(line, "B/s") || strings.Contains(line, "downloading")):
		if m := rePercent.FindStringSubmatch(line); len(m) == 2 {
			if pct, err := strconv.ParseFloat(m[1], 64); err == nil {
				frac := clamp01(pct / 100.0)
				for i := len(p.Items) - 1; i >= 0; i-- {
					if p.Items[i].Kind == "download" && p.Items[i].Status == StageRunning {
						p.Items[i].Progress = frac
						p.Items[i].Detail = fmt.Sprintf("下载中 %.0f%%", pct)
						p.recomputePercent()
						break
					}
				}
			}
		}
	case strings.HasPrefix(line, "The following derivation"):
		p.Summary = "正在准备构建任务…"
	case strings.HasPrefix(line, "The following file"):
		p.Summary = "正在准备下载预编译包…"
	case strings.Contains(line, "the current system"):
		if m := reSystemSwitch.FindStringSubmatch(line); len(m) == 2 {
			p.Summary = "正在切换至系统第 " + m[1] + " 代…"
		}
	case strings.HasPrefix(line, "activating system"):
		p.Summary = "正在激活新系统配置…"
	case strings.HasPrefix(line, "setting up setuid"), strings.HasPrefix(line, "setting up privileged"):
		p.Summary = "正在配置特权程序…"
	case strings.HasPrefix(line, "populating /etc"):
		p.Summary = "正在更新 /etc 配置文件…"
	case strings.HasPrefix(line, "installing GRUB"), strings.Contains(line, "bootloader"):
		p.Summary = "正在更新系统启动引导…"
	case strings.Contains(line, "shepherd"):
		if strings.Contains(line, "reloading") || strings.Contains(line, "loading") || strings.Contains(line, "Starting") {
			p.Summary = "正在更新系统服务状态…"
		}
	case strings.Contains(line, "Migrating profile generations") || strings.HasPrefix(line, "updating profile"):
		p.Summary = "正在切换新频道环境…"
	case strings.HasPrefix(line, "finding garbage collector roots"):
		if p.stageIndex("scan") >= 0 {
			p.startStage("scan", "正在扫描活动世代引用…")
		} else {
			p.Summary = "正在扫描可回收对象…"
		}
	case strings.HasPrefix(line, "deleting garbage"):
		if p.stageIndex("sweep") >= 0 {
			p.startStage("sweep", "正在清理未引用的构建产物…")
		} else {
			p.Summary = "正在清理未引用的构建产物…"
		}
	case strings.HasPrefix(line, "deleting '/gnu/store/"):
		p.gcDeleted++
		p.Metric = fmt.Sprintf("已清理 %d 项", p.gcDeleted)
		p.Summary = fmt.Sprintf("正在清理过期产物（已处理 %d 项）…", p.gcDeleted)
	case strings.HasPrefix(line, "deleting /var/guix/profiles/"):
		p.pruneDeleted++
		p.Metric = fmt.Sprintf("已清理 %d 个旧世代", p.pruneDeleted)
		p.Summary = fmt.Sprintf("正在移除旧世代（已处理 %d 个）…", p.pruneDeleted)
	case reFreedSpace.MatchString(line):
		if m := reFreedSpace.FindStringSubmatch(line); len(m) == 2 {
			p.Metric = "已释放 " + m[1]
			p.Summary = "已释放 " + m[1] + " 存储空间"
		}
	case reFreedPrefix.MatchString(line):
		if m := reFreedPrefix.FindStringSubmatch(line); len(m) == 2 {
			p.Metric = "已释放 " + m[1]
			p.Summary = "已释放 " + m[1] + " 存储空间"
		}
	case strings.Contains(line, "网络故障") && reRetryLine.MatchString(line):
		if m := reRetryLine.FindStringSubmatch(line); len(m) == 3 {
			p.Summary = fmt.Sprintf("网络波动，正在进行第 %s/%s 次重试…", m[1], m[2])
		}
	}
}

func hostOfURL(raw string) string {
	u, err := url.Parse(raw)
	if err == nil && u.Host != "" {
		return u.Host
	}
	return path.Base(raw)
}

func cleanUserError(msg string) string {
	s := strings.TrimSpace(strings.TrimPrefix(strings.TrimSpace(msg), "! "))
	if idx := strings.IndexByte(s, '\n'); idx >= 0 {
		s = strings.TrimSpace(s[:idx])
	}
	return s
}

func clamp01(v float64) float64 {
	if v < 0 {
		return 0
	}
	if v > 1 {
		return 1
	}
	return v
}

// --- runningJob 线程安全进度更新辅助方法 ---

func (j runningJob) initProgress(p *JobProgress) {
	if j.app == nil || j.job == nil || p == nil {
		return
	}
	j.app.mu.Lock()
	j.job.Progress = p
	j.app.mu.Unlock()
	j.app.emit(Event{Kind: JobLines, ID: j.job.ID})
}

func (j runningJob) updateProgress(fn func(*JobProgress)) {
	if j.app == nil || j.job == nil || fn == nil {
		return
	}
	j.app.mu.Lock()
	if j.job.Progress == nil {
		j.job.Progress = newJobProgress("generic", j.job.Title)
	}
	fn(j.job.Progress)
	j.app.mu.Unlock()
	j.app.emit(Event{Kind: JobLines, ID: j.job.ID})
}

func jobFromWriter(w io.Writer) (runningJob, bool) {
	j, ok := w.(runningJob)
	return j, ok
}

func formatStageDur(d time.Duration) string {
	if d <= 0 {
		return ""
	}
	secs := int(d.Seconds() + 0.5)
	if secs < 1 {
		return "<1s"
	}
	if secs < 60 {
		return fmt.Sprintf("%ds", secs)
	}
	return fmt.Sprintf("%d:%02d", secs/60, secs%60)
}

func serviceActionTitle(action, name string) string {
	switch action {
	case "start":
		return "启动服务 " + name
	case "stop":
		return "停止服务 " + name
	case "restart":
		return "重启服务 " + name
	case "reload":
		return "重载服务 " + name
	case "enable":
		return "启用服务 " + name
	case "disable":
		return "禁用服务 " + name
	default:
		return "执行服务操作 " + name
	}
}
