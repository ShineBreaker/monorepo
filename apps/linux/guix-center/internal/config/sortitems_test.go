package config

import (
	"errors"
	"path/filepath"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"testing"
)

const demoSvcID = "modules/system/svc.scm#%demo-services"
const demoPkgID = "modules/system/svc.scm#%demo-packages"

func serviceOrder(text string) []string {
	var out []string
	for _, line := range strings.Split(text, "\n") {
		line = strings.TrimSpace(line)
		if strings.HasPrefix(line, "(service ") {
			name := strings.TrimPrefix(line, "(service ")
			name = strings.TrimRight(name, ")")
			name = strings.TrimSuffix(name, "-service-type")
			out = append(out, name)
		}
	}
	return out
}

// TestSortByNameWithinGroups 名称排序只在组内进行：组边界不动。
func TestSortByNameWithinGroups(t *testing.T) {
	m := mustLoad(t, "testdata/sortrepo")
	changes, err := m.SortItems(demoSvcID, SortByName, false, nil)
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	got := serviceOrder(text)
	want := []string{"alpha", "zeta", "beta", "gamma"}
	if strings.Join(got, ",") != strings.Join(want, ",") {
		t.Errorf("顺序 = %v，want %v", got, want)
	}
	// 横幅仍在原位置：网络在前，桌面在后。
	ni := strings.Index(text, "—— 网络 ——")
	di := strings.Index(text, "—— 桌面 ——")
	if ni < 0 || di < 0 || ni > di {
		t.Error("横幅位置乱了")
	}
	// beta 的注释跟着 beta 走：注释块必须在 beta 前面且中间无其他 service。
	bi := strings.Index(text, "(service beta-service-type")
	ci := strings.Index(text, ";; beta 的说明。")
	if ci < 0 || ci > bi {
		t.Error("beta 的注释没跟着条目走")
	}
	between := text[ci:bi]
	if strings.Contains(between, "(service") {
		t.Error("beta 的注释和 beta 之间插进了别的服务")
	}
}

// TestSortPackagesDescending 无分组集合整体逆序。
func TestSortPackagesDescending(t *testing.T) {
	m := mustLoad(t, "testdata/sortrepo")
	changes, err := m.SortItems(demoPkgID, SortByName, true, nil)
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	zi := strings.Index(text, `"zpkg"`)
	ai := strings.Index(text, `"apkg"`)
	mi := strings.Index(text, `"mpkg"`)
	if !(zi < mi && mi < ai) {
		t.Errorf("逆序后位置 z=%d m=%d a=%d", zi, mi, ai)
	}
}

// TestSortByTime 时间键：未知时间升序排最后。
func TestSortByTime(t *testing.T) {
	m := mustLoad(t, "testdata/sortrepo")
	// 组内：zeta=100, alpha=200 → 组内 zeta 在前（已是）；交换值验证移动。
	times := []int64{200, 100, 300, 0}
	changes, err := m.SortItems(demoSvcID, SortByTime, false, times)
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	got := serviceOrder(text)
	// 网络组：alpha(100) 前 zeta(200) 后；桌面组：gamma(0→最后) 排 beta(300) 后。
	want := []string{"alpha", "zeta", "beta", "gamma"}
	if strings.Join(got, ",") != strings.Join(want, ",") {
		t.Errorf("时间排序 = %v，want %v", got, want)
	}
}

// TestSortAlreadySorted 已有序时无改动。
func TestSortAlreadySorted(t *testing.T) {
	m := mustLoad(t, copyRepo(t, "testdata/sortrepo"))
	changes, err := m.SortItems(demoSvcID, SortByName, false, nil)
	if err != nil || len(changes) != 1 {
		t.Fatalf("first sort: %v, %v", changes, err)
	}
	writeAndReload(t, m, changes)
	changes, err = m.SortItems(demoSvcID, SortByName, false, nil)
	if err != nil || len(changes) != 0 {
		t.Fatalf("second sort: %v, %v", changes, err)
	}
}

// TestSortRejectsStrings 字符串集合拒绝排序（顺序有语义）。
func TestSortRejectsStrings(t *testing.T) {
	m := mustLoad(t, "testdata/itemdoc")
	if _, err := m.SortItems(factArgsID, SortByName, false, nil); err == nil {
		t.Fatal("字符串集合应拒绝排序")
	}
}

func TestSortUsesQuotedInstanceNames(t *testing.T) {
	root := t.TempDir()
	const original = "(define %demo-services (list (simple-service 'z example-type 1) (udev-rules-service 'a rules)))\n"
	writeTestFile(t, filepath.Join(root, "config.scm"), original)
	m := mustLoad(t, root)
	changes, err := m.SortItems("config.scm#%demo-services", SortByName, false, nil)
	if err != nil || len(changes) != 1 || string(changes[0].New) != "(define %demo-services (list (udev-rules-service 'a rules) (simple-service 'z example-type 1)))\n" {
		t.Fatalf("sort: %v, %v", changes, err)
	}
}

func TestSortRefusesUnorderedOrMissingSourceItems(t *testing.T) {
	for _, name := range []string{"reverse", "overlap", "gap"} {
		t.Run(name, func(t *testing.T) {
			m := mustLoad(t, "testdata/sortrepo")
			col := collectionOfID(t, m, demoSvcID)
			switch name {
			case "reverse":
				col.Services[0], col.Services[1] = col.Services[1], col.Services[0]
			case "overlap":
				col.Services[1] = col.Services[0]
			case "gap":
				col.Services = append(col.Services[:1], col.Services[2:]...)
			}
			if changes, err := m.SortItems(col.ID, SortByName, false, nil); !errors.Is(err, errs.ErrUnsupportedShape) || len(changes) > 0 {
				t.Fatalf("%v %v", changes, err)
			}
		})
	}
}
