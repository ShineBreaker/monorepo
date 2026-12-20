// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

const modifyConfigScm = `(use-modules (gnu))

(define %system-desktop-modifications
  (modify-services %desktop-services
                   (delete console-font-service-type)
                   (elogind-service-type config =>
                                         (elogind-configuration
                                          (inherit config)
                                          (hibernate-mode '(shutdown))
                                          (handle-power-key 'lock)))
                   (delete gdm-service-type)
                   (guix-service-type config => (%system-guix-configuration config))
                   (delete mingetty-service-type)
                   (ntp-service-type config =>
                                     (ntp-configuration
                                      (inherit config)
                                      (servers '("cn.pool.ntp.org"))))
                   (delete screen-locker-service-type)))

(define %system
  (operating-system
   (host-name 'testhost)
   (services %system-desktop-modifications)))
`

func writeModifyRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), modifyConfigScm)
	return dir
}

func loadModifyRepo(t *testing.T) *Model {
	t.Helper()
	return mustLoad(t, writeModifyRepo(t))
}

// TestModifyServicesScan 验收子句扫描：删除与替换分列、记录字段进模型、
// 非记录替换不扫字段但子句仍在。
func TestModifyServicesScan(t *testing.T) {
	m := loadModifyRepo(t)
	c, err := m.Collection("config.scm#%system-desktop-modifications")
	if err != nil {
		t.Fatal(err)
	}
	if c.Kind != ModifyServices {
		t.Fatalf("kind = %s, want modify-services", c.Kind)
	}
	if c.Modify == nil || c.Modify.Base != "%desktop-services" {
		t.Fatalf("modify = %+v", c.Modify)
	}
	var deletes, replaces []ModifyClause
	for _, clause := range c.Modify.Clauses {
		switch clause.Kind {
		case ModifyDelete:
			deletes = append(deletes, clause)
		case ModifyReplace:
			replaces = append(replaces, clause)
		}
	}
	if len(deletes) != 4 {
		t.Errorf("删除子句 = %d, want 4", len(deletes))
	}
	if len(replaces) != 3 {
		t.Errorf("替换子句 = %d, want 3", len(replaces))
	}
	if deletes[0].TypeName != "console-font-service-type" {
		t.Errorf("首个删除 = %s", deletes[0].TypeName)
	}
	// elogind 是普通记录：记录节点在，字段扫出
	var elogind *ModifyClause
	for i := range c.Modify.Clauses {
		if c.Modify.Clauses[i].TypeName == "elogind-service-type" {
			elogind = &c.Modify.Clauses[i]
		}
	}
	if elogind == nil || elogind.Record == nil {
		t.Fatalf("elogind 子句 = %+v", elogind)
	}
	var found []string
	for _, f := range m.Fields {
		if strings.HasPrefix(f.ID, "config.scm#%system-desktop-modifications#mc1/") {
			found = append(found, f.Title)
		}
	}
	if len(found) != 2 {
		t.Errorf("elogind 字段 = %v, want [hibernate-mode handle-power-key]", found)
	}
	// guix 的替换是过程调用：子句在但无记录
	var guix *ModifyClause
	for i := range c.Modify.Clauses {
		if c.Modify.Clauses[i].TypeName == "guix-service-type" {
			guix = &c.Modify.Clauses[i]
		}
	}
	if guix == nil {
		t.Fatal("guix 子句缺失")
	}
	if guix.Record != nil {
		t.Errorf("guix 替换是过程调用，不该有记录节点")
	}
}

// TestRemoveModifyDelete 验收一键恢复：删除子句移除后类型回到隐式集合，
// 其余子句原样保留；替换子句拒绝移除。
func TestRemoveModifyDelete(t *testing.T) {
	m := loadModifyRepo(t)
	changes, err := m.RemoveModifyDelete("config.scm#%system-desktop-modifications", 2)
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if strings.Contains(got, "(delete gdm-service-type)") {
		t.Errorf("gdm 删除子句仍在:\n%s", got)
	}
	for _, keep := range []string{
		"(delete console-font-service-type)",
		"(delete mingetty-service-type)",
		"(delete screen-locker-service-type)",
		"elogind-service-type config =>",
	} {
		if !strings.Contains(got, keep) {
			t.Errorf("%s 不该被动:\n%s", keep, got)
		}
	}
	// 括号平衡
	if imbalance := checkBalance(changes[0].New); imbalance != "" {
		t.Errorf("括号不平衡: %s", imbalance)
	}
	// 替换子句拒绝
	m = loadModifyRepo(t)
	if _, err := m.RemoveModifyDelete("config.scm#%system-desktop-modifications", 1); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("移除替换子句错误 = %v", err)
	}
}

func checkBalance(data []byte) string {
	imb := sexp.Balance(data)
	if len(imb) > 0 {
		return imb[0].Message
	}
	return ""
}

// TestModifyReplaceFieldEdit 验收替换子句的字段编辑走普通 setField：
// 引号符号写入保留引号。
func TestModifyReplaceFieldEdit(t *testing.T) {
	m := loadModifyRepo(t)
	changes, err := m.SetField("config.scm#%system-desktop-modifications#mc1/handle-power-key", "suspend")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, "(handle-power-key 'suspend)") {
		t.Errorf("字段写入形状不对:\n%s", got)
	}
}

// TestImplicitServicesFromCheckout 验收隐式枚举：假 checkout 的静态解析
// 覆盖普通服务、变量与条件分支。
func TestImplicitServicesFromCheckout(t *testing.T) {
	cache := filepath.Join(t.TempDir(), "cache[custom]")
	t.Setenv("XDG_CACHE_HOME", cache)
	t.Setenv("HOME", t.TempDir())
	commit := "0123456789abcdef0123456789abcdef01234567"
	checkout := filepath.Join(cache, "guix", "checkouts", "fakecheckout")
	writeTestFile(t, filepath.Join(checkout, ".git", "HEAD"), "ref: refs/heads/master\n")
	writeTestFile(t, filepath.Join(checkout, ".git", "refs", "heads", "master"), commit+"\n")
	writeTestFile(t, filepath.Join(checkout, "gnu", "services", "base.scm"), `(define %base-services
  (list (service login-service-type)
        (service virtual-terminal-service-type)
        (service mingetty-service-type (mingetty-configuration (tty "tty1")))))
`)
	writeTestFile(t, filepath.Join(checkout, "gnu", "services", "desktop.scm"), `(define* (desktop-services-for-system #:optional (system (%current-system)))
  (cons* (if (target-64bit? (current-system))
             (service gdm-service-type)
             (service sddm-service-type))
         (service screen-locker-service-type)
         polkit-wheel-service
         %base-services))
`)

	dir := writeModifyRepo(t)
	writeTestFile(t, filepath.Join(dir, "channel.lock"), `(list (channel
       (name 'guix)
       (url "https://git.guix.gnu.org/guix.git")
       (commit "`+commit+`")))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	c, err := m.Collection("config.scm#%system-desktop-modifications")
	if err != nil {
		t.Fatal(err)
	}
	imp := c.Modify.ImplicitServices
	if len(imp) == 0 {
		t.Fatal("隐式枚举为空")
	}
	var names []string
	notes := map[string]string{}
	for _, s := range imp {
		names = append(names, s.TypeName)
		notes[s.TypeName] = s.Note
	}
	for _, want := range []string{
		"gdm-service-type/sddm-service-type",
		"screen-locker-service-type",
		"polkit-wheel-service",
		"login-service-type",
		"mingetty-service-type",
	} {
		found := false
		for _, name := range names {
			if name == want {
				found = true
			}
		}
		if !found {
			t.Errorf("隐式枚举缺 %s: %v", want, names)
		}
	}
	if notes["gdm-service-type/sddm-service-type"] != "条件分支: (target-64bit? (current-system))" {
		t.Errorf("条件分支标注缺失: %q", notes["gdm-service-type/sddm-service-type"])
	}
	if notes["polkit-wheel-service"] != "变量" {
		t.Errorf("变量标注 = %q", notes["polkit-wheel-service"])
	}
	for _, tc := range []struct {
		name, desktop, base string
		want                []string
	}{
		{"cons", "(cons desk %base-services)", "(define %base-services (list base))", []string{"desk", "base"}},
		{"list", "(list desk)", "(define %base-services (list base))", []string{"desk"}},
		{"computed-tail", "(cons* desk other-list)", "(define %base-services (list base))", []string{"desk", "?"}},
		{"computed-body", "(select-services desk)", "(define %base-services (list base))", nil},
		{"bad-cons", "(cons desk extra %base-services)", "(define %base-services (list base))", nil},
		{"base-procedure", "(cons desk %base-services)", "(define (%base-services x) (list phantom))", []string{"desk"}},
		{"computed-base", "(cons desk %base-services)", "(define %base-services (select-services phantom))", []string{"desk"}},
		{"quoted-body", "'(list phantom)", "(define %base-services (list base))", nil},
	} {
		t.Run(tc.name, func(t *testing.T) {
			writeTestFile(t, filepath.Join(checkout, "gnu", "services", "base.scm"), tc.base)
			writeTestFile(t, filepath.Join(checkout, "gnu", "services", "desktop.scm"), "(define (desktop-services-for-system) "+tc.desktop+")")
			var got []string
			for _, entry := range m.implicitServicesOf("%desktop-services") {
				got = append(got, entry.TypeName)
			}
			if !slices.Equal(got, tc.want) {
				t.Errorf("服务 = %v, want %v", got, tc.want)
			}
		})
	}
}

// TestImplicitServicesMissingLock 验收降级：没有 lock 或 checkout 时枚举
// 为空但加载不受阻。
func TestImplicitServicesMissingLock(t *testing.T) {
	m := loadModifyRepo(t)
	c, err := m.Collection("config.scm#%system-desktop-modifications")
	if err != nil {
		t.Fatal(err)
	}
	if len(c.Modify.ImplicitServices) != 0 {
		t.Errorf("无 lock 时枚举应为空: %v", c.Modify.ImplicitServices)
	}
}

// TestModifyUnknownClauseShapeRefused 验收 fail-closed：子句形状不在词表
// 内整个 define 不收成 modify 集合。
func TestModifyUnknownClauseShapeRefused(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(define %x
  (modify-services %desktop-services
                   (delete foo-service-type)
                   (weird-clause-shape 1 2)))

(define %system
  (operating-system
   (host-name 'h)
   (services %x)))
`)
	m := mustLoad(t, dir)
	c, err := m.Collection("config.scm#%x")
	if err == nil && c.Kind == ModifyServices {
		t.Errorf("未知子句形状不该收成 modify-services: %+v", c.Modify)
	}
	if err == nil && c.Modify != nil {
		t.Errorf("未知子句形状不该有 Modify: %+v", c.Modify)
	}
}
