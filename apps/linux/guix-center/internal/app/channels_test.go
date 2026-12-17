package app

import (
	"bufio"
	"context"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// shellHeader points executable test fixtures at the shell of the build environment.
func shellHeader(t *testing.T) string {
	t.Helper()
	sh, err := exec.LookPath("sh")
	if err != nil {
		t.Fatal(err)
	}
	return "#!" + sh + "\n"
}

// fakeGuix 放一个假的 guix 脚本到 binDir，describe 输出 text，
// 其余子命令退出码 1 并留痕（失败路径测试用）。
func fakeGuix(t *testing.T, text string) {
	t.Helper()
	home := t.TempDir()
	t.Setenv("HOME", home)
	bin := t.TempDir()
	// 输出内容写进脚本本身：作业运行器用最小环境，注入的变量传不进去。
	script := shellHeader(t) +
		"if [ \"$1\" = \"describe\" ]; then cat '" + filepath.Join(bin, "describe.out") + "'; exit 0; fi\n" +
		"exit 1\n"
	for path, content := range map[string]string{"guix": script, "describe.out": text} {
		mode := os.FileMode(0o644)
		if path == "guix" {
			mode = 0o755
		}
		if err := os.WriteFile(filepath.Join(bin, path), []byte(content), mode); err != nil {
			t.Fatal(err)
		}
	}
	t.Setenv("PATH", bin+string(os.PathListSeparator)+os.Getenv("PATH"))
}

func writeOldLock(t *testing.T, root, content string) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(root, "channel.lock"), []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

// TestLockChannels 端到端：guix describe 的输出原子写进 channel.lock，
// 写入入快照链，恢复到基线拿回旧锁的字节。
func TestLockChannels(t *testing.T) {
	fakeGuix(t, "(list (channel (name 'guix) (url \"https://git.savannah.gnu.org/git/guix.git\") (commit \"0123456789abcdef0123456789abcdef01234567\")))\n")
	a := New()
	root := writeFixture(t)
	writeOldLock(t, root, "OLD LOCK CONTENT\n")
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()

	if err := a.LockChannels(); err != nil {
		t.Fatalf("LockChannels: %v", err)
	}
	got, err := os.ReadFile(filepath.Join(root, "channel.lock"))
	if err != nil {
		t.Fatal(err)
	}
	if string(got) != "(list (channel (name 'guix) (url \"https://git.savannah.gnu.org/git/guix.git\") (commit \"0123456789abcdef0123456789abcdef01234567\")))\n" {
		t.Fatalf("lock content = %q", got)
	}

	// 快照链：初始状态基线（含旧锁）+ 锁定频道。
	snaps, err := a.Snapshots()
	if err != nil {
		t.Fatal(err)
	}
	if len(snaps) != 2 {
		t.Fatalf("snapshots = %d, want 2", len(snaps))
	}
	if snaps[0].Subject != "锁定频道" {
		t.Errorf("tip = %q", snaps[0].Subject)
	}
	if snaps[1].Subject != "初始状态" {
		t.Errorf("baseline = %q", snaps[1].Subject)
	}

	// 恢复基线：旧锁逐字节回来。
	if err := a.RestoreTo(snaps[1].Hash); err != nil {
		t.Fatalf("restore: %v", err)
	}
	restored, err := os.ReadFile(filepath.Join(root, "channel.lock"))
	if err != nil {
		t.Fatal(err)
	}
	if string(restored) != "OLD LOCK CONTENT\n" {
		t.Fatalf("restored lock = %q", restored)
	}
}

// TestLockChannelsNoChannels 没有 channels.scm 时锁定失败关闭。
func TestLockChannelsNoChannels(t *testing.T) {
	fakeGuix(t, "x")
	a := New()
	root := writeFixture(t)
	if err := os.Remove(filepath.Join(root, "channels.scm")); err != nil {
		t.Fatal(err)
	}
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	if err := a.LockChannels(); err == nil {
		t.Fatal("expected error without channels.scm")
	}
	// 不产生 channel.lock。
	if _, err := os.Stat(filepath.Join(root, "channel.lock")); !os.IsNotExist(err) {
		t.Error("lock file written despite missing channels.scm")
	}
}

func TestFirstLockSurvivesEditsAndRestores(t *testing.T) {
	const lock = "(list (channel (name 'guix) (commit \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\")))\n"
	fakeGuix(t, lock)
	a := New()
	root := writeFixture(t)
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	if err := a.LockChannels(); err != nil {
		t.Fatal(err)
	}
	if a.Plan().Lock != filepath.Join(root, "channel.lock") {
		t.Fatalf("plan after first lock: %q", a.Plan().Lock)
	}
	if err := a.AddPackage("modules/packages/base.scm#%packages-base", "bat"); err != nil {
		t.Fatal(err)
	}
	hist, err := a.Snapshots()
	if err != nil || len(hist) != 3 {
		t.Fatalf("history=%v, err=%v", hist, err)
	}
	g := deploy.Git{Dir: root}
	data, err := g.HistoryFile(context.Background(), hist[0].Hash, "channel.lock")
	if err != nil || string(data) != lock {
		t.Fatalf("lock after edit: %q, %v", data, err)
	}
	if err := a.RestoreTo(hist[2].Hash); err != nil {
		t.Fatal(err)
	}
	if a.Plan().Lock != "" {
		t.Fatalf("plan after restore: %q", a.Plan().Lock)
	}
}

func TestFindChannelsKeepsResultsPerRequest(t *testing.T) {
	started, release := make(chan struct{}), make(chan struct{})
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		q := r.URL.Query().Get("search")
		if q == "slow" {
			close(started)
			<-release
		}
		if r.URL.Path != "/channels" {
			t.Errorf("path=%s", r.URL.Path)
		}
		io.WriteString(w, "[{\"name\":\""+q+"\"}]")
	}))
	defer server.Close()
	a := New()
	a.catalog = catalog.New(server.URL, nil, 0)
	done := make(chan struct{})
	lookup := func(query string) {
		hits, err := a.FindChannels(context.Background(), query)
		if err != nil || len(hits) != 1 || hits[0].Name != query {
			t.Errorf("%s: hits=%v err=%v", query, hits, err)
		}
	}
	go func() { defer close(done); lookup("slow") }()
	<-started
	lookup("fast")
	close(release)
	<-done
}

func TestLockChannelsPreservesOldLockOnUnpinnedDescribe(t *testing.T) {
	fakeGuix(t, "(list (channel (name 'guix) (branch \"main\")))")
	a := New()
	root := writeFixture(t)
	const old = "(list (channel (name 'guix) (commit \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\")))"
	writeOldLock(t, root, old)
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	if err := a.LockChannels(); err == nil {
		t.Fatal("accepted a branch-only describe")
	}
	data, err := os.ReadFile(filepath.Join(root, "channel.lock"))
	if err != nil || string(data) != old {
		t.Fatalf("lock %q, err %v", data, err)
	}
}

func testBaseline() []channelPin {
	return []channelPin{
		{Name: "guix", URL: "https://git.savannah.gnu.org/git/guix.git", Branch: "master", Commit: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
		{Name: "bluebox", URL: "https://codeberg.org/lapislazuli/bluebox", Branch: "main", Commit: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"},
		{Name: "nonguix", URL: "https://gitlab.com/nonguix/nonguix", Branch: "master", Commit: "cccccccccccccccccccccccccccccccccccccccc"},
	}
}

// TestSynthesizePinnedChannels 钉住其余频道的合成：未选中的浮动声明得到
// 行内 commit，选中的原样不动，%default-channels 按需替换。
func TestSynthesizePinnedChannels(t *testing.T) {
	src := `(cons* (channel
         (name 'guix)
         (url "https://git.savannah.gnu.org/git/guix.git"))
       (channel (name 'bluebox)
                (url "https://codeberg.org/lapislazuli/bluebox")
                (branch "main"))
       %default-channels)
`
	out, needed, err := synthesizePinnedChannels([]byte(src), testBaseline(), []string{"bluebox"}, nil)
	if err != nil {
		t.Fatal(err)
	}
	if !needed {
		t.Fatal("pinning guix should edit the file")
	}
	text := string(out)
	// guix 的声明钉在基线提交，行内插入不改其他字节。
	if !strings.Contains(text, `(url "https://git.savannah.gnu.org/git/guix.git") (commit "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"))`) {
		t.Errorf("guix pin missing:\n%s", text)
	}
	// 选中的 bluebox 没有 commit。
	if strings.Contains(text, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb") {
		t.Errorf("bluebox pinned though selected:\n%s", text)
	}
	// guix 已有显式声明，%default-channels 替换为空列表而不是重复定义。
	if strings.Contains(text, "%default-channels") {
		t.Errorf("reference survived:\n%s", text)
	}
	if strings.Count(text, "(name 'guix)") != 1 {
		t.Errorf("guix defined %d times:\n%s", strings.Count(text, "(name 'guix)"), text)
	}
	// 合成结果仍然解析，形状没坏。
	if _, err := sexp.Parse(out); err != nil {
		t.Fatalf("synthesized text does not parse: %v", err)
	}
}

func TestSynthesizePinnedChannelsExplicitCommit(t *testing.T) {
	src := `(cons* (channel
         (name 'guix)
         (url "https://git.savannah.gnu.org/git/guix.git"))
       (channel (name 'bluebox)
                (url "https://codeberg.org/lapislazuli/bluebox")
                (commit "cccccccccccccccccccccccccccccccccccccccc"))
       %default-channels)
`
	// -c guix -C <提交>：目标钉到显式提交，bluebox 已有 commit 不动。
	out, needed, err := synthesizePinnedChannels([]byte(src), testBaseline(), []string{"guix"}, map[string]string{
		"guix": "dddddddddddddddddddddddddddddddddddddddd",
	})
	if err != nil {
		t.Fatal(err)
	}
	if !needed {
		t.Fatal("explicit pin should edit the file")
	}
	text := string(out)
	if !strings.Contains(text, `(url "https://git.savannah.gnu.org/git/guix.git") (commit "dddddddddddddddddddddddddddddddddddddddd")`) {
		t.Errorf("explicit pin missing:\n%s", text)
	}
	// 声明里已有的 commit（bluebox）在选中集外且已锁定，原样保留。
	if !strings.Contains(text, `(commit "cccccccccccccccccccccccccccccccccccccccc")`) {
		t.Errorf("pre-existing commit must survive:\n%s", text)
	}
	if _, err := sexp.Parse(out); err != nil {
		t.Fatalf("synthesized text does not parse: %v", err)
	}

	// 已有 commit 的频道被选为目标时替换其值而不是追加第二个钉子。
	out2, _, err := synthesizePinnedChannels([]byte(src), testBaseline(), []string{"bluebox"}, map[string]string{
		"bluebox": "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
	})
	if err != nil {
		t.Fatal(err)
	}
	text2 := string(out2)
	if strings.Contains(text2, "cccccccccccccccccccccccccccccccccccccccc") {
		t.Errorf("old commit must be replaced:\n%s", text2)
	}
	if strings.Count(text2, `(commit "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee")`) != 1 {
		t.Errorf("exactly one new pin expected:\n%s", text2)
	}
}

func TestSynthesizePinnedChannelsDefaultsExpansion(t *testing.T) {
	// guix 只出现在 %default-channels 里：替换成钉住的完整定义。
	src := `(cons* (channel
         (name 'nonguix)
         (url "https://gitlab.com/nonguix/nonguix"))
       %default-channels)
`
	out, needed, err := synthesizePinnedChannels([]byte(src), testBaseline(), []string{"nonguix"}, nil)
	if err != nil {
		t.Fatal(err)
	}
	if !needed {
		t.Fatal("expanding the default channels should edit the file")
	}
	text := string(out)
	if strings.Contains(text, "%default-channels") {
		t.Errorf("reference survived:\n%s", text)
	}
	if !strings.Contains(text, `(commit`+"\n"+`         "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")`) {
		t.Errorf("default guix pin missing:\n%s", text)
	}
	// 选中的 nonguix 不被钉，文件里没有它的提交。
	if strings.Contains(text, "cccccccccccccccccccccccccccccccccccccccc") {
		t.Errorf("nonguix pinned though selected:\n%s", text)
	}
	if _, err := sexp.Parse(out); err != nil {
		t.Fatalf("synthesized text does not parse: %v", err)
	}
}

func TestSynthesizePinnedChannelsImplicitGuixResolved(t *testing.T) {
	// 全量更新 guix 只来自 %default-channels：解析出的提交继承默认定义并钉住。
	src := `(cons* (channel
         (name 'nonguix)
         (url "https://gitlab.com/nonguix/nonguix"))
       %default-channels)
`
	out, needed, err := synthesizePinnedChannels([]byte(src), testBaseline(), []string{"guix", "nonguix"}, map[string]string{
		"guix": "ffffffffffffffffffffffffffffffffffffffff",
	})
	if err != nil {
		t.Fatal(err)
	}
	if !needed {
		t.Fatal("pinning the implicit guix channel should edit the file")
	}
	text := string(out)
	if !strings.Contains(text, `(inherit (car %default-channels))`) {
		t.Errorf("implicit guix should inherit default channel: %s", text)
	}
	if !strings.Contains(text, `(commit
         "ffffffffffffffffffffffffffffffffffffffff")`) {
		t.Errorf("implicit guix pin missing: %s", text)
	}
	if strings.Contains(text, "cccccccccccccccccccccccccccccccccccccccc") {
		t.Errorf("selected nonguix must stay floating: %s", text)
	}
	if _, err := sexp.Parse(out); err != nil {
		t.Fatalf("synthesized text does not parse: %v", err)
	}

	// 显式 guix 已声明时，default 尾巴替换成空列表，不重复定义。
	src2 := `(cons* (channel
         (name 'guix)
         (url "https://git.savannah.gnu.org/git/guix.git"))
       %default-channels)
`
	out2, _, err := synthesizePinnedChannels([]byte(src2), testBaseline(), []string{"guix"}, map[string]string{
		"guix": "ffffffffffffffffffffffffffffffffffffffff",
	})
	if err != nil {
		t.Fatal(err)
	}
	text2 := string(out2)
	if strings.Contains(text2, "%default-channels") {
		t.Errorf("default reference should disappear with explicit guix: %s", text2)
	}
	if strings.Count(text2, `(commit "ffffffffffffffffffffffffffffffffffffffff")`) != 1 {
		t.Errorf("explicit guix should be pinned once: %s", text2)
	}
	if _, err := sexp.Parse(out2); err != nil {
		t.Fatalf("synthesized text does not parse: %v", err)
	}
}

func TestSynthesizePinnedChannelsSkipsLocked(t *testing.T) {
	// 已写死 commit 的声明不动；未选中浮动频道以外的编辑不必要。
	src := `(list (channel
        (name 'guix)
        (url "https://git.savannah.gnu.org/git/guix.git")
        (commit "dddddddddddddddddddddddddddddddddddddddd"))
      (channel
        (name 'bluebox)
        (url "https://codeberg.org/lapislazuli/bluebox")))
`
	out, needed, err := synthesizePinnedChannels([]byte(src), testBaseline(), []string{"guix", "bluebox"}, nil)
	if err != nil {
		t.Fatal(err)
	}
	if needed {
		t.Errorf("everything selected or pinned, no edit expected:\n%s", out)
	}
	if string(out) != src {
		t.Errorf("text changed though unneeded:\n%s", out)
	}
}

func TestSynthesizePinnedChannelsMissingBaseline(t *testing.T) {
	// 未选中的频道没有已部署提交可钉住：拒绝合成，不静默放行浮动。
	src := `(list (channel
        (name 'bluebox)
        (url "https://codeberg.org/lapislazuli/bluebox"))
      (channel
        (name 'nonguix)
        (url "https://gitlab.com/nonguix/nonguix")))
`
	_, _, err := synthesizePinnedChannels([]byte(src), testBaseline()[:2], []string{"bluebox"}, nil)
	if err == nil || !strings.Contains(err.Error(), "nonguix") {
		t.Fatalf("err = %v", err)
	}
}

func TestValidateChannelSelection(t *testing.T) {
	root := writeFixture(t)
	a := New()
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	m := a.Model()
	if err := validateChannelSelection(m, []string{"guix"}); err != nil {
		t.Errorf("guix is declared and floating: %v", err)
	}
	if err := validateChannelSelection(m, []string{"nonexistent"}); err == nil || !strings.Contains(err.Error(), "nonexistent") {
		t.Errorf("undeclared channel: %v", err)
	}
	if err := validateChannelSelection(nil, []string{"guix"}); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("nil model: %v", err)
	}
}

// TestValidateChannelSelectionPinned 写死 commit 的频道不能单独更新。
func TestValidateChannelSelectionPinned(t *testing.T) {
	root := writeFixture(t)
	if err := os.WriteFile(filepath.Join(root, "channels.scm"), []byte(`(cons* (channel
         (name 'guix)
         (url "https://git.savannah.gnu.org/git/guix.git")
         (commit "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"))
       %default-channels)
`), 0o644); err != nil {
		t.Fatal(err)
	}
	a := New()
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	if err := validateChannelSelection(a.Model(), []string{"guix"}); err == nil || !strings.Contains(err.Error(), "guix") {
		t.Fatalf("pinned channel: %v", err)
	}
}

func TestPullChannelsGuards(t *testing.T) {
	a := New()
	if _, err := a.PullChannels(); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("no repo: %v", err)
	}
	root := writeFixture(t)
	if err := os.Remove(filepath.Join(root, "channels.scm")); err != nil {
		t.Fatal(err)
	}
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	if _, err := a.PullChannels(); err == nil || !strings.Contains(err.Error(), "channels.scm") {
		t.Errorf("no channels.scm: %v", err)
	}
	if _, err := a.PullChannels("guix", "", "bluebox"); err == nil {
		t.Error("empty name accepted")
	}
}

// fakeGuixPull 放一个能描述与拉取的假 guix：describe 按格式输出基线，
// pull 把 -C 的文件抄到 capture 并退出 0。返回 capture 的路径。
func fakeGuixPull(t *testing.T, describeJSON, describeLock, capture string) string {
	t.Helper()
	home := t.TempDir()
	t.Setenv("HOME", home)
	bin := t.TempDir()
	script := shellHeader(t) + `if [ "$1" = "describe" ]; then
  if [ "$2" = "-f" ] && [ "$3" = "json" ]; then cat '` + describeJSON + `'; exit 0; fi
  cat '` + describeLock + `'; exit 0
fi
if [ "$1" = "pull" ]; then
  cp "$3" '` + capture + `' 2>/dev/null || cp "$4" '` + capture + `'
  exit 0
fi
exit 1
`
	for path, content := range map[string]string{"guix": script} {
		if err := os.WriteFile(filepath.Join(bin, path), []byte(content), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	t.Setenv("PATH", bin+string(os.PathListSeparator)+os.Getenv("PATH"))
	return capture
}

// TestPullChannelsPartialPinsRest 端到端：部分更新合成钉住其余频道的临时
// 文件，guix pull 收到的是这份文件而不是仓库的 channels.scm。
func TestPullChannelsPartialPinsRest(t *testing.T) {
	dir := t.TempDir()
	json := filepath.Join(dir, "describe.json")
	lock := filepath.Join(dir, "describe.lock")
	capture := filepath.Join(dir, "capture.scm")
	if err := os.WriteFile(json, []byte(`[{"name":"guix","url":"https://git.savannah.gnu.org/git/guix.git","branch":"master","commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},{"name":"nonguix","url":"https://gitlab.com/nonguix/nonguix","branch":"master","commit":"cccccccccccccccccccccccccccccccccccccccc"}]`), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(lock, []byte(`(list (channel
        (name 'guix)
        (url "https://git.savannah.gnu.org/git/guix.git")
        (branch "master")
        (commit
         "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"))
      (channel
        (name 'nonguix)
        (url "https://gitlab.com/nonguix/nonguix")
        (branch "master")
        (commit
         "cccccccccccccccccccccccccccccccccccccccc")))
`), 0o644); err != nil {
		t.Fatal(err)
	}
	fakeGuixPull(t, json, lock, capture)
	a := New()
	root := writeFixture(t)
	if err := os.WriteFile(filepath.Join(root, "channels.scm"), []byte(`(list (channel
        (name 'guix)
        (url "https://git.savannah.gnu.org/git/guix.git"))
      (channel
        (name 'nonguix)
        (url "https://gitlab.com/nonguix/nonguix")))
`), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	done := make(chan Event, 8)
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			done <- e
		}
	}
	if _, err := a.PullChannels("guix"); err != nil {
		t.Fatal(err)
	}
	if e := <-done; e.Err != nil {
		t.Fatalf("pull job: %v", e.Err)
	}
	captured, err := os.ReadFile(capture)
	if err != nil {
		t.Fatalf("guix pull never ran or captured nothing: %v", err)
	}
	text := string(captured)
	// 选中的 guix 保持浮动，未选中的 nonguix 钉在基线提交。
	if strings.Contains(text, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa") {
		t.Errorf("guix pinned though selected:\n%s", text)
	}
	if !strings.Contains(text, `(url "https://gitlab.com/nonguix/nonguix") (commit "cccccccccccccccccccccccccccccccccccccccc"))`) {
		t.Errorf("nonguix pin missing:\n%s", text)
	}
	if _, err := sexp.Parse(captured); err != nil {
		t.Errorf("synthesized file does not parse: %v", err)
	}
	// 更新成功后自动锁定：channel.lock 被写成 guix describe 的输出，
	// 不再是夹具的旧内容或不存在。
	lockData, err := os.ReadFile(filepath.Join(root, "channel.lock"))
	if err != nil {
		t.Fatalf("自动锁定没有写 channel.lock: %v", err)
	}
	if !strings.Contains(string(lockData), "cccccccccccccccccccccccccccccccccccccccc") {
		t.Errorf("自动锁定的内容与 describe 输出不符:\n%s", lockData)
	}
}

// TestPullChannelsAllUsesOriginalFile 全量更新不合成临时文件：guix pull
// 收到的字节与仓库的 channels.scm 分毫不差。
func TestPullChannelsAllUsesOriginalFile(t *testing.T) {
	dir := t.TempDir()
	json := filepath.Join(dir, "describe.json")
	lock := filepath.Join(dir, "describe.lock")
	capture := filepath.Join(dir, "capture.scm")
	for path, text := range map[string]string{
		json: `[]`,
		lock: "(list (channel (name 'guix) (commit \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\")))",
	} {
		if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	fakeGuixPull(t, json, lock, capture)
	a := New()
	root := writeFixture(t)
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	done := make(chan Event, 8)
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			done <- e
		}
	}
	if _, err := a.PullChannels(); err != nil {
		t.Fatal(err)
	}
	if e := <-done; e.Err != nil {
		t.Fatalf("pull job: %v", e.Err)
	}
	want, err := os.ReadFile(filepath.Join(root, "channels.scm"))
	if err != nil {
		t.Fatal(err)
	}
	got, err := os.ReadFile(capture)
	if err != nil {
		t.Fatalf("guix pull never ran or captured nothing: %v", err)
	}
	if string(got) != string(want) {
		t.Errorf("full pull must hand over the original file:\ngot %q\nwant %q", got, want)
	}
}

// TestRefreshIndexesJobRunsAsJob 手动缓存刷新进作业流：作业完成后事件就绪。
func TestRefreshIndexesJobRunsAsJob(t *testing.T) {
	a := New()
	defer a.WaitIdle()
	done := make(chan Event, 4)
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			done <- e
		}
	}
	id, err := a.RefreshIndexesJob()
	if err != nil {
		t.Fatal(err)
	}
	if id == "" {
		t.Fatal("no job id")
	}
	e := <-done
	if e.Err != nil {
		t.Fatalf("rebuild job: %v", e.Err)
	}
	jobs := a.Jobs()
	if len(jobs) == 0 || jobs[0].Title != "重建频道索引" {
		t.Fatalf("jobs = %+v", jobs)
	}
	if a.IndexesBuilding() {
		t.Error("still building after the job ended")
	}
}

// TestRefreshIndexesSingleFlight 索引重建单飞：进行中到来的请求不并发
// 另起重建，当前这趟结束后用最新状态补跑一次（多个请求合并成一次），
// SnapshotReady 到达时 IndexesBuilding 已经清除。
func TestRefreshIndexesSingleFlight(t *testing.T) {
	dir := t.TempDir()
	bin := t.TempDir()
	fifo := filepath.Join(dir, "events")
	if err := syscall.Mkfifo(fifo, 0o600); err != nil {
		t.Fatal(err)
	}
	fifoFile, err := os.OpenFile(fifo, os.O_RDWR, 0)
	if err != nil {
		t.Fatal(err)
	}
	lines := make(chan string, 16)
	go func() {
		sc := bufio.NewScanner(fifoFile)
		for sc.Scan() {
			lines <- sc.Text()
		}
	}()
	count := filepath.Join(dir, "count")
	gate := filepath.Join(dir, "gate")
	script := shellHeader(t) + `if [ "$1" = "describe" ]; then
  if [ "$2" = "-f" ] && [ "$3" = "json" ]; then echo '[]'; exit 0; fi
  echo "(list (channel (name 'guix) (url \"https://example.invalid/guix.git\") (commit \"abc\")))"
  exit 0
fi
if [ "$1" = "time-machine" ] || { [ "$1" = "repl" ] && [ "$2" = "-q" ]; }; then
  n=0
  [ -f '` + count + `' ] && n=$(cat '` + count + `')
  n=$((n + 1))
  echo "$n" > '` + count + `'
  echo "start $n" > '` + fifo + `'
  while [ "$(cat '` + gate + `' 2>/dev/null || echo 0)" -lt "$n" ]; do sleep 0.01; done
  echo "end $n" > '` + fifo + `'
  if [ "$n" = "1" ]; then echo "first pass fails" >&2; exit 1; fi
  echo linux
  exit 0
fi
exit 1
`
	if err := os.WriteFile(filepath.Join(bin, "guix"), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("PATH", bin+string(os.PathListSeparator)+os.Getenv("PATH"))

	a := New()
	t.Cleanup(func() { fifoFile.Close() })
	t.Cleanup(a.WaitIdle)
	t.Cleanup(func() { _ = os.WriteFile(gate, []byte("9"), 0o644) })
	type ready struct {
		err      error
		building bool
	}
	readyCh := make(chan ready, 8)
	a.Notify = func(e Event) {
		if e.Kind == SnapshotReady {
			readyCh <- ready{err: e.Err, building: a.IndexesBuilding()}
		}
	}
	await := func(want string) {
		t.Helper()
		select {
		case got := <-lines:
			if got != want {
				t.Fatalf("guix repl event = %q, want %q", got, want)
			}
		case <-time.After(15 * time.Second):
			t.Fatalf("timed out waiting for %q", want)
		}
	}

	a.RefreshIndexes()
	await("start 1")
	if !a.IndexesBuilding() {
		t.Fatal("IndexesBuilding = false while the first pass runs")
	}
	// 第一趟仍在跑：多个请求只推进索引版本，合并成结束后的补跑。
	a.RefreshIndexes()
	a.RefreshIndexes()
	if err := os.WriteFile(gate, []byte("1"), 0o644); err != nil {
		t.Fatal(err)
	}
	await("end 1")
	await("start 2")
	if !a.IndexesBuilding() {
		t.Fatal("IndexesBuilding = false between coalesced passes")
	}
	if err := os.WriteFile(gate, []byte("2"), 0o644); err != nil {
		t.Fatal(err)
	}
	await("end 2")
	select {
	case r := <-readyCh:
		if r.err != nil {
			t.Errorf("rebuild event error: %v", r.err)
		}
		if r.building {
			t.Error("SnapshotReady fired while IndexesBuilding was still true")
		}
	case <-time.After(15 * time.Second):
		t.Fatal("timed out waiting for SnapshotReady")
	}
	if a.IndexesBuilding() {
		t.Error("IndexesBuilding still true after rebuild")
	}
	if data, err := os.ReadFile(count); err != nil || strings.TrimSpace(string(data)) != "2" {
		t.Errorf("rebuild passes = %q (%v), want 2", data, err)
	}
}

// TestPullChannelsRebuildsIndexes 更新频道成功后自动重建索引缓存：
// 不点「刷新缓存」，重建也启动并跑完。
func TestPullChannelsRebuildsIndexes(t *testing.T) {
	dir := t.TempDir()
	bin := t.TempDir()
	lockText := filepath.Join(dir, "describe.lock")
	if err := os.WriteFile(lockText, []byte(`(list (channel
        (name 'guix)
        (url "https://git.savannah.gnu.org/git/guix.git")
        (branch "master")
        (commit "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")))
`), 0o644); err != nil {
		t.Fatal(err)
	}
	fifo := filepath.Join(dir, "events")
	if err := syscall.Mkfifo(fifo, 0o600); err != nil {
		t.Fatal(err)
	}
	fifoFile, err := os.OpenFile(fifo, os.O_RDWR, 0)
	if err != nil {
		t.Fatal(err)
	}
	lines := make(chan string, 16)
	go func() {
		sc := bufio.NewScanner(fifoFile)
		for sc.Scan() {
			lines <- sc.Text()
		}
	}()
	gate := filepath.Join(dir, "gate")
	script := shellHeader(t) + `if [ "$1" = "describe" ]; then
  if [ "$2" = "-f" ] && [ "$3" = "json" ]; then echo '[]'; exit 0; fi
  cat '` + lockText + `'
  exit 0
fi
if [ "$1" = "pull" ]; then exit 0; fi
if [ "$1" = "time-machine" ] || { [ "$1" = "repl" ] && [ "$2" = "-q" ]; }; then
  echo "start 1" > '` + fifo + `'
  while [ "$(cat '` + gate + `' 2>/dev/null || echo 0)" -lt 1 ]; do sleep 0.01; done
  echo "end 1" > '` + fifo + `'
  echo linux
  exit 0
fi
exit 1
`
	if err := os.WriteFile(filepath.Join(bin, "guix"), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("PATH", bin+string(os.PathListSeparator)+os.Getenv("PATH"))

	a := New()
	root := writeFixture(t)
	if err := a.OpenHeadless(root); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { fifoFile.Close() })
	t.Cleanup(a.WaitIdle)
	t.Cleanup(func() { _ = os.WriteFile(gate, []byte("9"), 0o644) })
	done := make(chan Event, 16)
	all := make(chan Event, 64)
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			done <- e
		}
		all <- e
	}
	await := func(want string) {
		t.Helper()
		select {
		case got := <-lines:
			if got != want {
				t.Fatalf("guix repl event = %q, want %q", got, want)
			}
		case <-time.After(15 * time.Second):
			t.Fatalf("timed out waiting for %q", want)
		}
	}

	if _, err := a.PullChannels(); err != nil {
		t.Fatal(err)
	}
	select {
	case e := <-done:
		if e.Err != nil {
			t.Fatalf("pull job: %v", e.Err)
		}
	case <-time.After(15 * time.Second):
		t.Fatal("timed out waiting for the pull job")
	}
	await("start 1")
	if !a.IndexesBuilding() {
		t.Error("index rebuild did not start after the channel pull")
	}
	if err := os.WriteFile(gate, []byte("1"), 0o644); err != nil {
		t.Fatal(err)
	}
	await("end 1")
	for a.IndexesBuilding() {
		select {
		case <-all:
		case <-time.After(15 * time.Second):
			t.Fatal("index rebuild did not finish after the channel pull")
		}
	}
}
