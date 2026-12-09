// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"path/filepath"
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/locales"
)

// wizardState holds form signals for the 7-scenario simple-service creation wizard.
type wizardState struct {
	open      *ui.Signal[bool]
	kind      *ui.Signal[string] // config.SimpleServiceKind
	layer     *ui.Signal[string] // "system" | "home"
	collID    *ui.Signal[string]
	name      *ui.Signal[string]
	desc      *ui.Signal[string]
	err       *ui.Signal[string]
	openAfter *ui.Signal[bool]

	// Scenario 1: file-map
	fileScope   *ui.Signal[string] // "home-xdg" | "home-files" | "etc"
	fileTarget  *ui.Signal[string]
	fileInline  *ui.Signal[bool]
	fileSource  *ui.Signal[string]
	fileContent *ui.Signal[string]

	// Scenario 2: env-vars
	envKey   *ui.Signal[string]
	envValue *ui.Signal[string]

	// Scenario 3: shepherd
	shepherdTimer *ui.Signal[bool]
	provision     *ui.Signal[string]
	requirement   *ui.Signal[string]
	command       *ui.Signal[string]
	schedule      *ui.Signal[string]
	createScript  *ui.Signal[bool]
	scriptPath    *ui.Signal[string]

	// Scenario 4: udev
	udevUsePkg  *ui.Signal[bool]
	udevRuleExp *ui.Signal[string]
	udevFile    *ui.Signal[string]
	udevGroups  *ui.Signal[string]

	// Scenario 5: activation
	actBody *ui.Signal[string]

	// Scenario 6: guix-mirror
	mirrorURLs *ui.Signal[string]
	mirrorKey  *ui.Signal[string]

	// Scenario 7: hosts / extra-special-file
	specialMode   *ui.Signal[bool]
	hostIP        *ui.Signal[string]
	hostCanonical *ui.Signal[string]
	hostAliases   *ui.Signal[string]
	specialPath   *ui.Signal[string]
	specialTarget *ui.Signal[string]

	previewEd  *editor.State
	previewRaw string
}

func defaultWizardState() wizardState {
	return wizardState{
		open:          ui.NewSignal(false),
		kind:          ui.NewSignal(string(config.SimpleFileMap)),
		layer:         ui.NewSignal("home"),
		collID:        ui.NewSignal(""),
		name:          ui.NewSignal(""),
		desc:          ui.NewSignal(""),
		err:           ui.NewSignal(""),
		openAfter:     ui.NewSignal(true),
		fileScope:     ui.NewSignal("home-xdg"),
		fileTarget:    ui.NewSignal(""),
		fileInline:    ui.NewSignal(false),
		fileSource:    ui.NewSignal(""),
		fileContent:   ui.NewSignal(""),
		envKey:        ui.NewSignal(""),
		envValue:      ui.NewSignal(""),
		shepherdTimer: ui.NewSignal(false),
		provision:     ui.NewSignal(""),
		requirement:   ui.NewSignal(""),
		command:       ui.NewSignal(""),
		schedule:      ui.NewSignal("#~(calendar-event #:hours '(22) #:minutes '(0))"),
		createScript:  ui.NewSignal(true),
		scriptPath:    ui.NewSignal(""),
		udevUsePkg:    ui.NewSignal(false),
		udevRuleExp:   ui.NewSignal(""),
		udevFile:      ui.NewSignal("99-custom.rules"),
		udevGroups:    ui.NewSignal(""),
		actBody:       ui.NewSignal("(mkdir-p \"/var/lib/my-app\")"),
		mirrorURLs:    ui.NewSignal("https://mirror.sjtu.edu.cn/guix"),
		mirrorKey:     ui.NewSignal(""),
		specialMode:   ui.NewSignal(false),
		hostIP:        ui.NewSignal("127.0.0.1"),
		hostCanonical: ui.NewSignal(""),
		hostAliases:   ui.NewSignal(""),
		specialPath:   ui.NewSignal("/etc/"),
		specialTarget: ui.NewSignal(""),
	}
}

func (w *wizardState) reset() {
	w.open.Set(false)
	w.err.Set("")
	w.previewEd = nil
	w.previewRaw = ""
}

type wizardScenario struct {
	kind  config.SimpleServiceKind
	label string
	hint  string
	layer string // default layer
}

var wizardScenarios = []wizardScenario{
	{config.SimpleFileMap, "映射配置文件", "etc / ~/.config / ~/ 映射仓库文件或内嵌文本", "home"},
	{config.SimpleEnvVars, "环境变量", "自动追加到已有环境变量服务或新建条目", "home"},
	{config.SimpleShepherd, "守护 / 定时任务", "shepherd-service 常驻守护或 shepherd-timer 定时任务，可选自动建脚本", "home"},
	{config.SimpleUdev, "硬件 udev 规则", "udev-rules-service 自定义规则或引入规则包", "system"},
	{config.SimpleActivation, "激活钩子脚本", "部署激活时执行的 Guile gexp 脚本骨架", "system"},
	{config.SimpleGuixMirror, "镜像源 / 公钥", "guix-extension 增补 substitute 镜像源与 Ed25519 公钥", "system"},
	{config.SimpleHostsSpecial, "Hosts / 特殊软链", "hosts-service-type 域名映射或 extra-special-file 软链", "system"},
}

// wizardScenarioForServiceType maps a searched extension service-type name to
// its best matching wizard scenario and layer.
func wizardScenarioForServiceType(name string) (config.SimpleServiceKind, string, bool) {
	switch name {
	case "etc-service-type":
		return config.SimpleFileMap, "system", true
	case "home-files-service-type", "home-xdg-configuration-files-service-type":
		return config.SimpleFileMap, "home", true
	case "home-environment-variables-service-type":
		return config.SimpleEnvVars, "home", true
	case "shepherd-root-service-type":
		return config.SimpleShepherd, "system", true
	case "home-shepherd-service-type":
		return config.SimpleShepherd, "home", true
	case "udev-service-type", "udev-rules-service":
		return config.SimpleUdev, "system", true
	case "activation-service-type":
		return config.SimpleActivation, "system", true
	case "home-activation-service-type":
		return config.SimpleActivation, "home", true
	case "guix-service-type":
		return config.SimpleGuixMirror, "system", true
	case "hosts-service-type", "special-files-service-type", "extra-special-file":
		return config.SimpleHostsSpecial, "system", true
	}
	return "", "", false
}

// openServiceWizard opens the 7-scenario complex service wizard, pre-selecting
// kind and layer and choosing the first matching writable service collection.
func (s *Shell) openServiceWizard(kind config.SimpleServiceKind, layer string) {
	if kind == "" {
		kind = config.SimpleFileMap
	}
	if layer == "" {
		for _, sc := range wizardScenarios {
			if sc.kind == kind {
				layer = sc.layer
				break
			}
		}
	}
	if layer == "" {
		layer = "system"
	}
	s.wizard.kind.Set(string(kind))
	s.wizard.layer.Set(layer)
	if kind == config.SimpleFileMap {
		if layer == "system" {
			s.wizard.fileScope.Set("etc")
		} else {
			s.wizard.fileScope.Set("home-xdg")
		}
	}
	s.wizard.err.Set("")
	s.wizard.collID.Set(s.defaultWizardCollection(layer))
	s.wizard.open.Set(true)
}

func (s *Shell) wizardCollections(layer string) []Collection {
	var all, matched []Collection
	for _, col := range s.src.Collections() {
		if col.Kind != "services" || col.Modify != nil || col.Replica != nil {
			continue
		}
		all = append(all, col)
		if col.Layer == layer {
			matched = append(matched, col)
		}
	}
	if len(matched) > 0 {
		return matched
	}
	return all
}

func (s *Shell) defaultWizardCollection(layer string) string {
	cols := s.wizardCollections(layer)
	if len(cols) > 0 {
		return cols[0].ID
	}
	return ""
}

func (s *Shell) currentWizardSpec() config.SimpleServiceSpec {
	w := &s.wizard
	layer := config.System
	if w.layer.Peek() == "home" {
		layer = config.Home
	}
	spec := config.SimpleServiceSpec{
		Kind:           config.SimpleServiceKind(w.kind.Peek()),
		Layer:          layer,
		Name:           strings.TrimSpace(w.name.Peek()),
		Description:    strings.TrimSpace(w.desc.Peek()),
		FileScope:      w.fileScope.Peek(),
		FileTarget:     strings.TrimSpace(w.fileTarget.Peek()),
		FileInline:     w.fileInline.Peek(),
		FileSource:     strings.TrimSpace(w.fileSource.Peek()),
		FileContent:    w.fileContent.Peek(),
		CreateAsset:    !w.fileInline.Peek(),
		EnvKey:         strings.TrimSpace(w.envKey.Peek()),
		EnvValue:       w.envValue.Peek(),
		ShepherdTimer:  w.shepherdTimer.Peek(),
		Provision:      strings.TrimSpace(w.provision.Peek()),
		Requirement:    splitCSVOrSpace(w.requirement.Peek()),
		Command:        strings.TrimSpace(w.command.Peek()),
		Schedule:       strings.TrimSpace(w.schedule.Peek()),
		CreateScript:   w.createScript.Peek(),
		ScriptPath:     strings.TrimSpace(w.scriptPath.Peek()),
		UdevUsePackage: w.udevUsePkg.Peek(),
		UdevRuleExpr:   strings.TrimSpace(w.udevRuleExp.Peek()),
		UdevRuleFile:   strings.TrimSpace(w.udevFile.Peek()),
		UdevGroups:     splitCSVOrSpace(w.udevGroups.Peek()),
		ActivationBody: strings.TrimSpace(w.actBody.Peek()),
		MirrorURLs:     splitLinesTrim(w.mirrorURLs.Peek()),
		PublicKey:      strings.TrimSpace(w.mirrorKey.Peek()),
		SpecialFile:    w.specialMode.Peek(),
		HostIP:         strings.TrimSpace(w.hostIP.Peek()),
		HostCanonical:  strings.TrimSpace(w.hostCanonical.Peek()),
		HostAliases:    splitCSVOrSpace(w.hostAliases.Peek()),
		SpecialPath:    strings.TrimSpace(w.specialPath.Peek()),
		SpecialTarget:  strings.TrimSpace(w.specialTarget.Peek()),
	}
	if spec.Kind == config.SimpleFileMap && !spec.FileInline && spec.FileSource == "" && spec.FileTarget != "" {
		spec.FileSource = "files/rules/" + filepath.Base(spec.FileTarget)
	}
	if spec.Kind == config.SimpleShepherd && spec.CreateScript && spec.ScriptPath == "" && spec.Name != "" {
		spec.ScriptPath = "files/scripts/" + spec.Name
	}
	return spec
}

func (s *Shell) applyServiceWizard() {
	adv := s.adv()
	if adv == nil {
		s.wizard.err.Set(locales.SnippetNoSource())
		return
	}
	spec := s.currentWizardSpec()
	collID := s.wizard.collID.Peek()
	var createdPath string
	err := s.recordUndoable("添加自定义服务 "+orText(spec.Name, string(spec.Kind)), func() error {
		var applyErr error
		createdPath, applyErr = adv.ApplySimpleService(collID, spec)
		return applyErr
	})
	if err != nil {
		s.wizard.err.Set(err.Error())
		return
	}
	s.wizard.err.Set("")
	s.wizard.open.Set(false)
	s.toastInfo("已添加自定义服务", orText(spec.Name, string(spec.Kind)))
	if createdPath != "" && s.wizard.openAfter.Peek() {
		s.openRepoFileForEdit(createdPath, true)
	}
}

func (s *Shell) serviceWizardDialog() {
	ui.Watch(func() bool { return s.wizard.open.Get() }, func(open, was bool) {
		if was && !open {
			s.wizard.previewEd = nil
			s.wizard.previewRaw = ""
		}
	})
	ui.DialogBase(s.wizard.open, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(
			style.Width(860),
			style.Height(680),
			style.Padding(pagePadding),
			style.Gap(cardGap),
			style.Radius(dialogRadius),
			style.Background(palSurfaceContainerHigh),
			style.BorderWidth(1),
			style.BorderColor(palOutlineVariant),
		)
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10)).Children(func() {
			ui.Column().Style(style.Grow(1), style.Gap(2)).Children(func() {
				ui.Text("添加自定义 / 扩展服务向导").Style(style.FontWeight(style.Bold), style.FontSize(16))
				ui.Text("覆盖 7 类高频 simple-service 场景，自动补齐 use-modules 与配套脚本文件。").Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant))
			})
			textButton(locales.ActionCancel()).OnClick(func() {
				s.wizard.open.Set(false)
			})
			filledButton("创建并写入").OnClick(func() {
				s.applyServiceWizard()
			})
		})

		// 7 scenario pills
		ui.Dynamic(func() {
			cur := s.wizard.kind.Get()
			ui.Row().Style(style.Width(style.Fill), style.Gap(6), style.Wrap(true)).Children(func() {
				for _, sc := range wizardScenarios {
					item := sc
					tone := ""
					if cur == string(item.kind) {
						tone = "accent"
					}
					clickableChipTip(item.label, tone, item.hint, func() {
						s.wizard.kind.Set(string(item.kind))
						s.wizard.layer.Set(item.layer)
						s.wizard.collID.Set(s.defaultWizardCollection(item.layer))
						if item.kind == config.SimpleFileMap {
							if item.layer == "system" {
								s.wizard.fileScope.Set("etc")
							} else {
								s.wizard.fileScope.Set("home-xdg")
							}
						}
						s.wizard.err.Set("")
					})
				}
			})
		})

		ui.Show(func() bool { return s.wizard.err.Get() != "" }, func() {
			ui.Text(func() string { return s.wizard.err.Get() }).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
		})

		ui.ScrollView().Style(style.Width(style.Fill), style.Grow(1)).Children(func() {
			ui.Column().Style(style.Width(style.Fill), style.Gap(12)).Children(func() {
				// Common target & metadata row
				ui.Dynamic(func() {
					_ = s.srcRev.Get()
					layer := s.wizard.layer.Get()
					cols := s.wizardCollections(layer)
					ids := make([]string, len(cols))
					for i, c := range cols {
						ids[i] = c.ID
					}
					prefGroup("归属与名称", func() {
						prefRow(false, "配置层", "", func() {
							ui.Row().Style(style.Gap(6)).Children(func() {
								sysTone, homeTone := "", ""
								if layer == "system" {
									sysTone = "accent"
								} else {
									homeTone = "accent"
								}
								clickableChip("System 系统", sysTone, func() {
									s.wizard.layer.Set("system")
									s.wizard.collID.Set(s.defaultWizardCollection("system"))
								})
								clickableChip("Home 用户", homeTone, func() {
									s.wizard.layer.Set("home")
									s.wizard.collID.Set(s.defaultWizardCollection("home"))
								})
							})
						})
						if len(ids) > 0 {
							prefRow(false, "目标服务集合", "生成条目将插入此集合并自动补齐该文件 use-modules", func() {
								ui.Select(s.wizard.collID, ids).Style(style.Width(style.Fill), style.Grow(1))
							})
						}
						prefRow(false, "条目名称", "Scheme 符号（如 my-sync-timer、custom-etc）", func() {
							ti := ui.TextInput(s.wizard.name)
							ti.Placeholder("例如 my-service")
							ti.Style(style.Width(style.Fill), style.Grow(1))
						})
						prefRow(true, "说明注释", "可选，生成为条目上方 ;; 注释", func() {
							ti := ui.TextInput(s.wizard.desc)
							ti.Placeholder("一句话说明用途")
							ti.Style(style.Width(style.Fill), style.Grow(1))
						})
					})
				})

				// Scenario-specific fields
				ui.Dynamic(func() {
					kind := config.SimpleServiceKind(s.wizard.kind.Get())
					s.wizardScenarioFields(kind)
				})

				// Live deterministic preview
				ui.Dynamic(func() {
					// Track every wizard input signal so preview stays live.
					_ = s.wizard.kind.Get()
					_ = s.wizard.layer.Get()
					_ = s.wizard.collID.Get()
					_ = s.wizard.name.Get()
					_ = s.wizard.desc.Get()
					_ = s.wizard.fileScope.Get()
					_ = s.wizard.fileTarget.Get()
					_ = s.wizard.fileInline.Get()
					_ = s.wizard.fileSource.Get()
					_ = s.wizard.fileContent.Get()
					_ = s.wizard.envKey.Get()
					_ = s.wizard.envValue.Get()
					_ = s.wizard.shepherdTimer.Get()
					_ = s.wizard.provision.Get()
					_ = s.wizard.requirement.Get()
					_ = s.wizard.command.Get()
					_ = s.wizard.schedule.Get()
					_ = s.wizard.createScript.Get()
					_ = s.wizard.scriptPath.Get()
					_ = s.wizard.udevUsePkg.Get()
					_ = s.wizard.udevRuleExp.Get()
					_ = s.wizard.udevFile.Get()
					_ = s.wizard.udevGroups.Get()
					_ = s.wizard.actBody.Get()
					_ = s.wizard.mirrorURLs.Get()
					_ = s.wizard.mirrorKey.Get()
					_ = s.wizard.specialMode.Get()
					_ = s.wizard.hostIP.Get()
					_ = s.wizard.hostCanonical.Get()
					_ = s.wizard.hostAliases.Get()
					_ = s.wizard.specialPath.Get()
					_ = s.wizard.specialTarget.Get()

					adv := s.adv()
					if adv == nil {
						return
					}
					plan, err := adv.PlanSimpleService(s.wizard.collID.Peek(), s.currentWizardSpec())
					if err != nil {
						ui.Text("填写必填项后实时预览 S-exp："+err.Error()).Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant))
						return
					}
					ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
						ui.Row().Style(style.Align(style.Center), style.Gap(6), style.Wrap(true)).Children(func() {
							ui.Text("实时预览").Style(style.FontSize(12), style.FontWeight(style.Bold))
							for _, mod := range plan.Modules {
								chip("("+mod+")", "")
							}
							for _, f := range plan.Files {
								lbl := "将新建: " + f.Path
								if f.Executable {
									lbl += " (+x)"
								}
								chip(lbl, "ok")
							}
						})
						if plan.Entry != "" {
							if s.wizard.previewEd == nil || s.wizard.previewRaw != plan.Entry {
								s.wizard.previewRaw = plan.Entry
								s.wizard.previewEd = newSourcePreview(plan.Entry)
							}
							h := float32(min(max(s.wizard.previewEd.Buffer.LineCount(), 3), 10)*20 + 12)
							ui.Box().Style(
								style.Width(style.Fill),
								style.Height(h),
								style.Padding(6),
								style.Radius(controlRadius),
								style.Background(palSurfaceContainerLowest),
								style.BorderWidth(1),
								style.BorderColor(palOutlineVariant),
							).Children(func() {
								editor.View(s.wizard.previewEd).Style(style.Width(style.Fill), style.Height(style.Fill))
							})
						}
					})
				})
			})
		})
	})
}

func (s *Shell) wizardScenarioFields(kind config.SimpleServiceKind) {
	w := &s.wizard
	switch kind {
	case config.SimpleFileMap:
		prefGroup("映射配置文件参数", func() {
			prefRow(false, "作用域", "", func() {
				ui.Select(w.fileScope, []string{"home-xdg", "home-files", "etc"})
			})
			prefRow(false, "目标路径", "相对 /etc、~/.config 或 ~ 的路径（如 foo/config.toml）", func() {
				ti := ui.TextInput(w.fileTarget)
				ti.Placeholder("例如 app/config.conf")
				ti.Style(style.Width(style.Fill), style.Grow(1))
			})
			prefRow(false, "内联 plain-file", "关闭则在仓库 files/rules/ 新建外部文件并用 local-file 引用", func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(12)).Children(func() {
					ui.Switch(w.fileInline, "内联文本")
					ui.Switch(w.openAfter, "创建后立即打开编辑")
				})
			})
			ui.Show(func() bool { return !w.fileInline.Get() }, func() {
				prefRow(true, "仓库源文件路径", "留空默认 files/rules/<文件名>", func() {
					ti := ui.TextInput(w.fileSource)
					ti.Placeholder("files/rules/config.conf")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
			}, func() {
				prefRow(true, "内联正文", "", func() {
					ti := ui.TextInput(w.fileContent)
					ti.Placeholder("配置内容")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
			})
		})
	case config.SimpleEnvVars:
		prefGroup("环境变量参数", func() {
			prefRow(false, "变量名", "若仓库已有环境变量服务则自动追加，否则新建 simple-service", func() {
				ti := ui.TextInput(w.envKey)
				ti.Placeholder("例如 EDITOR")
				ti.Style(style.Width(style.Fill), style.Grow(1))
			})
			prefRow(true, "变量值", "", func() {
				ti := ui.TextInput(w.envValue)
				ti.Placeholder("例如 nvim")
				ti.Style(style.Width(style.Fill), style.Grow(1))
			})
		})
	case config.SimpleShepherd:
		prefGroup("Shepherd 守护 / 定时任务参数", func() {
			prefRow(false, "运行模式", "", func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(12)).Children(func() {
					ui.Switch(w.shepherdTimer, "定时任务 (shepherd-timer)")
					ui.Switch(w.createScript, "自动生成 files/scripts/ 可执行脚本")
				})
			})
			prefRow(false, "Provision 符号", "留空默认与条目名一致", func() {
				ti := ui.TextInput(w.provision)
				ti.Placeholder("my-daemon")
				ti.Style(style.Width(style.Fill), style.Grow(1))
			})
			prefRow(false, "依赖服务", "逗号或空格分隔（如 networking, dbus）", func() {
				ti := ui.TextInput(w.requirement)
				ti.Placeholder("dbus")
				ti.Style(style.Width(style.Fill), style.Grow(1))
			})
			ui.Show(func() bool { return w.shepherdTimer.Get() }, func() {
				prefRow(false, "定时排期", "calendar-event gexp 表达式", func() {
					ti := ui.TextInput(w.schedule)
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
			})
			ui.Show(func() bool { return w.createScript.Get() }, func() {
				prefRow(true, "脚本路径", "留空默认 files/scripts/<名称>，创建后保留 +x", func() {
					ti := ui.TextInput(w.scriptPath)
					ti.Placeholder("files/scripts/my-daemon")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
			}, func() {
				prefRow(true, "启动命令", "可执行路径或命令", func() {
					ti := ui.TextInput(w.command)
					ti.Placeholder("/run/current-system/profile/bin/my-tool")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
			})
		})
	case config.SimpleUdev:
		prefGroup("硬件 Udev 规则参数", func() {
			prefRow(false, "引用已有规则包", "开启则生成 udev-service-type 包列表，否则生成 udev-rules-service", func() {
				ui.Switch(w.udevUsePkg, "使用规则包符号")
			})
			ui.Show(func() bool { return !w.udevUsePkg.Get() }, func() {
				prefRow(false, "规则文件名", "留空时下方按包符号直接传入 udev-rules-service", func() {
					ti := ui.TextInput(w.udevFile)
					ti.Placeholder("99-device.rules")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
				prefRow(false, "附加用户组", "可选，逗号分隔（如 plugdev, adbusers）", func() {
					ti := ui.TextInput(w.udevGroups)
					ti.Placeholder("plugdev")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
			})
			prefRow(true, "规则包符号 / 规则内容", "", func() {
				ti := ui.TextInput(w.udevRuleExp)
				ti.Placeholder("例如 android-udev-rules 或 SUBSYSTEM==\"usb\", MODE=\"0660\"")
				ti.Style(style.Width(style.Fill), style.Grow(1))
			})
		})
	case config.SimpleActivation:
		prefGroup("激活钩子参数", func() {
			prefRow(true, "Guile 激活体", "写入 (with-imported-modules '((guix build utils)) #~(begin …))", func() {
				ti := ui.TextInput(w.actBody)
				ti.Style(style.Width(style.Fill), style.Grow(1))
			})
		})
	case config.SimpleGuixMirror:
		prefGroup("Substitute 镜像源参数", func() {
			prefRow(false, "镜像源 URL", "每行一个地址", func() {
				ti := ui.TextInput(w.mirrorURLs)
				ti.Placeholder("https://mirror.sjtu.edu.cn/guix")
				ti.Style(style.Width(style.Fill), style.Grow(1))
			})
			prefRow(true, "Ed25519 公钥", "可选；留空则 authorized-keys 写 '()", func() {
				ti := ui.TextInput(w.mirrorKey)
				ti.Placeholder("(public-key (ecc ...))")
				ti.Style(style.Width(style.Fill), style.Grow(1))
			})
		})
	case config.SimpleHostsSpecial:
		prefGroup("Hosts / 特殊软链参数", func() {
			prefRow(false, "类型切换", "", func() {
				ui.Switch(w.specialMode, "创建 extra-special-file 特殊软链（关闭则为 hosts-service-type）")
			})
			ui.Show(func() bool { return w.specialMode.Get() }, func() {
				prefRow(false, "系统目标路径", "", func() {
					ti := ui.TextInput(w.specialPath)
					ti.Placeholder("/usr/bin/env")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
				prefRow(true, "目标表达式", "Scheme 表达式（如 (file-append coreutils \"/bin/env\")）", func() {
					ti := ui.TextInput(w.specialTarget)
					ti.Placeholder("(file-append coreutils \"/bin/env\")")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
			}, func() {
				prefRow(false, "IP 地址", "", func() {
					ti := ui.TextInput(w.hostIP)
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
				prefRow(false, "主域名", "", func() {
					ti := ui.TextInput(w.hostCanonical)
					ti.Placeholder("my-server.local")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
				prefRow(true, "别名", "可选，逗号或空格分隔", func() {
					ti := ui.TextInput(w.hostAliases)
					ti.Placeholder("srv1, srv")
					ti.Style(style.Width(style.Fill), style.Grow(1))
				})
			})
		})
	}
}

func splitCSVOrSpace(s string) []string {
	s = strings.ReplaceAll(s, ",", " ")
	return strings.Fields(s)
}

func splitLinesTrim(s string) []string {
	var out []string
	for _, line := range strings.Split(s, "\n") {
		if t := strings.TrimSpace(line); t != "" {
			out = append(out, t)
		}
	}
	return out
}
