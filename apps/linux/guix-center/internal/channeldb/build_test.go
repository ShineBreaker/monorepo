package channeldb

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

func miniCheckout(t *testing.T) Checkout {
	t.Helper()
	dir, err := filepath.Abs("testdata/mini")
	if err != nil {
		t.Fatal(err)
	}
	return Checkout{
		Dir:    dir,
		URL:    "https://example.org/mini.git",
		Commit: "1234567890abcdef1234567890abcdef12345678",
		Time:   time.Unix(1720000000, 0),
	}
}

func TestBuildMini(t *testing.T) {
	idx, err := BuildFor(context.Background(), miniCheckout(t), "mini", t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	if idx.Channel != "mini" || idx.Commit != miniCheckout(t).Commit {
		t.Fatalf("索引头 = %+v", idx)
	}
	if len(idx.Packages) != 5 {
		t.Fatalf("包数 = %d, 想要 5: %+v", len(idx.Packages), idx.Packages)
	}
	if len(idx.Services) != 2 {
		t.Fatalf("服务数 = %d, 想要 2: %+v", len(idx.Services), idx.Services)
	}
	if idx.Skipped != 0 {
		t.Fatalf("skipped = %d, 想要 0", idx.Skipped)
	}

	alpha := findPackage(t, idx, "alpha")
	wantAlpha := Package{
		Name:        "alpha",
		Version:     "1.0",
		Synopsis:    "Alpha adventure game",
		Description: "Alpha is a game with @code{levels} and the @command{alpha} command.",
		Module:      "gnu packages games",
		Channel:     "mini",
		HomePage:    "https://example.org/alpha",
		License:     "license:gpl3+, license:expat",
		Location:    "gnu/packages/games.scm",
		BuildSystem: "gnu-build-system",
		Inputs:      []string{"zlib", "ncurses", "libfoo"},
	}
	if !reflect.DeepEqual(alpha, wantAlpha) {
		t.Fatalf("alpha = %#v\n想要 %#v", alpha, wantAlpha)
	}
	if strings.Contains(strings.Join(alpha.Inputs, ","), "pkg-config") {
		t.Fatal("native-inputs 不应进 Inputs")
	}

	beta := findPackage(t, idx, "beta")
	if beta.Version != "2.0" || beta.BuildSystem != "" || len(beta.Inputs) != 0 {
		t.Fatalf("继承包 beta = %+v", beta)
	}

	epsilon := findPackage(t, idx, "epsilon")
	if epsilon.Version != "5.0" || epsilon.BuildSystem != "trivial-build-system" {
		t.Fatalf("let 包裹的 epsilon = %+v", epsilon)
	}

	gamma := findPackage(t, idx, "gamma")
	if gamma.Version != "3.0" || gamma.Module != "gnu packages tools" {
		t.Fatalf("gamma = %+v", gamma)
	}
	if len(gamma.Inputs) != 2 || gamma.Inputs[0] != "openssl" || gamma.Inputs[1] != "gamma" {
		t.Fatalf("gamma inputs = %+v", gamma.Inputs)
	}

	demo := findService(t, idx, "demo")
	if demo.ConfigType != "demo-configuration" || demo.Module != "gnu services demo" {
		t.Fatalf("demo = %+v", demo)
	}
	wantFields := []ServiceField{
		{Name: "package", Default: "openssh", HasDefault: true, Opaque: true},
		{Name: "port", Default: "22", HasDefault: true},
		{Name: "enable?", Default: "#t", HasDefault: true},
		{Name: "extra"},
	}
	if !reflect.DeepEqual(demo.Fields, wantFields) {
		t.Fatalf("demo 字段 = %+v\n想要 %+v", demo.Fields, wantFields)
	}

	ng := findService(t, idx, "demo-ng")
	if len(ng.Fields) != 5 {
		t.Fatalf("demo-ng 字段数 = %d: %+v", len(ng.Fields), ng.Fields)
	}
	checks := []ServiceField{
		{Name: "host", Default: "\"localhost\"", Type: "string", HasDefault: true, Doc: "The host to listen on."},
		{Name: "port", Default: "2222", Type: "integer", HasDefault: true, Doc: "The port to listen on."},
		{Name: "names", Default: "'(\"alpha\" \"beta\")", Type: "list-of-strings", HasDefault: true, Doc: "Names to serve."},
		{Name: "service-name", Default: "'demo", Type: "symbol", HasDefault: true, Doc: "The Shepherd service name."},
	}
	for _, want := range checks {
		got := findField(t, ng.Fields, want.Name)
		if !reflect.DeepEqual(got, want) {
			t.Fatalf("字段 %s = %+v, 想要 %+v", want.Name, got, want)
		}
	}
	flag := findField(t, ng.Fields, "flag")
	wantFlag := ServiceField{Name: "flag", Type: "maybe-boolean", Doc: "Whether the demo is enabled."}
	if !reflect.DeepEqual(flag, wantFlag) {
		t.Fatalf("flag = %+v, 想要 %+v", flag, wantFlag)
	}
}

func TestBuildCacheHit(t *testing.T) {
	cache := t.TempDir()
	checkout := miniCheckout(t)
	start := time.Now()
	first, err := Build(context.Background(), checkout, cache)
	if err != nil {
		t.Fatal(err)
	}
	firstDuration := time.Since(start)

	files := cacheFiles(t, cache)
	if len(files) != 1 {
		t.Fatalf("缓存文件数 = %d: %v", len(files), files)
	}
	wantSuffix := "-" + checkout.Commit[:12] + ".json"
	if !strings.HasSuffix(files[0], wantSuffix) {
		t.Fatalf("缓存文件名 = %q, 想要后缀 %q", files[0], wantSuffix)
	}

	start = time.Now()
	second, err := Build(context.Background(), checkout, cache)
	if err != nil {
		t.Fatal(err)
	}
	secondDuration := time.Since(start)
	if secondDuration > firstDuration*3+100*time.Millisecond {
		t.Fatalf("第二次构建耗时 %v 超过第一次 %v 的 3 倍余量", secondDuration, firstDuration)
	}
	if !second.BuiltAt.Equal(first.BuiltAt) {
		t.Fatalf("缓存命中改了构建时间: %v != %v", second.BuiltAt, first.BuiltAt)
	}
	first.BuiltAt = second.BuiltAt
	if !reflect.DeepEqual(first, second) {
		t.Fatalf("缓存命中结果不一致:\n%+v\n%+v", first, second)
	}
}

func TestBuildCommitChangeReplacesCache(t *testing.T) {
	cache := t.TempDir()
	checkout := miniCheckout(t)
	first, err := Build(context.Background(), checkout, cache)
	if err != nil {
		t.Fatal(err)
	}
	checkout.Commit = "abcdefabcdefabcdefabcdefabcdefabcdefabcd"
	second, err := Build(context.Background(), checkout, cache)
	if err != nil {
		t.Fatal(err)
	}
	if second.Commit != checkout.Commit {
		t.Fatalf("新索引 commit = %q", second.Commit)
	}
	if len(second.Packages) != len(first.Packages) || len(second.Services) != len(first.Services) {
		t.Fatalf("换提交后索引内容变化: %d/%d -> %d/%d",
			len(first.Packages), len(first.Services), len(second.Packages), len(second.Services))
	}
	files := cacheFiles(t, cache)
	if len(files) != 1 {
		t.Fatalf("换提交后缓存文件数 = %d: %v", len(files), files)
	}
	if !strings.Contains(files[0], checkout.Commit[:12]) {
		t.Fatalf("缓存文件名 %q 不含新 commit", files[0])
	}
}

func TestBuildReusesUnchangedFilesByMtime(t *testing.T) {
	root := t.TempDir()
	copyTree(t, "testdata/mini", root)
	checkout := miniCheckout(t)
	checkout.Dir = root
	cache := t.TempDir()
	if _, err := Build(context.Background(), checkout, cache); err != nil {
		t.Fatal(err)
	}

	path := filepath.Join(root, "gnu", "packages", "games.scm")
	info, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	broken := strings.Repeat("(", int(info.Size()))
	if err := os.WriteFile(path, []byte(broken), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Chtimes(path, info.ModTime(), info.ModTime()); err != nil {
		t.Fatal(err)
	}

	checkout.Commit = "ffffffffffffffffffffffffffffffffffffffff"
	idx, err := Build(context.Background(), checkout, cache)
	if err != nil {
		t.Fatal(err)
	}
	if idx.Skipped != 0 {
		t.Fatalf("mtime 未变的文件被重新解析，skipped = %d", idx.Skipped)
	}
	if len(idx.Packages) != 5 {
		t.Fatalf("包数 = %d, 想要复用 5", len(idx.Packages))
	}
}

func TestBuildBrokenFileCounted(t *testing.T) {
	root := t.TempDir()
	copyTree(t, "testdata/mini", root)
	copyTree(t, "testdata/broken", root)
	checkout := miniCheckout(t)
	checkout.Dir = root
	idx, err := Build(context.Background(), checkout, t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	if idx.Skipped != 1 {
		t.Fatalf("skipped = %d, 想要 1", idx.Skipped)
	}
	if len(idx.Packages) != 5 {
		t.Fatalf("损坏文件不应影响其它包: %d", len(idx.Packages))
	}
}

func TestBuildBadServiceRecordSkipped(t *testing.T) {
	root := t.TempDir()
	copyTree(t, "testdata/mini", root)
	bad := `(define-record-type* <bad-configuration>
  bad-configuration make-bad-configuration
  bad-configuration?
  (broken))
`
	if err := writeFile(filepath.Join(root, "gnu", "services", "bad.scm"), bad); err != nil {
		t.Fatal(err)
	}
	checkout := miniCheckout(t)
	checkout.Dir = root
	idx, err := Build(context.Background(), checkout, t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	if idx.Skipped != 1 {
		t.Fatalf("skipped = %d, 想要 1", idx.Skipped)
	}
	if len(idx.Services) != 2 {
		t.Fatalf("形状不符的记录不应进入索引: %+v", idx.Services)
	}
}

func TestBuildCanceledContext(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := Build(ctx, miniCheckout(t), t.TempDir()); err == nil {
		t.Fatal("取消的 context 应返回错误")
	}
}

func TestServiceFieldJSON(t *testing.T) {
	field := ServiceField{Name: "port", Default: "22", Type: "integer", HasDefault: true}
	data, err := json.Marshal(field)
	if err != nil {
		t.Fatal(err)
	}
	want := `{"name":"port","default":"22","type":"integer","has_default":true}`
	if string(data) != want {
		t.Fatalf("JSON = %s, 想要 %s", data, want)
	}
}

// parseServiceField parses one service definition and returns its first field.
func parseServiceField(t *testing.T, src string) ServiceField {
	t.Helper()
	parsed, err := sexp.Parse([]byte(src))
	if err != nil {
		t.Fatal(err)
	}
	form := parsed.Root.Forms()[0]
	svc, ok, bad := serviceOf(parsed, form, "gnu services test")
	if !ok || bad {
		t.Fatalf("serviceOf: ok=%v bad=%v", ok, bad)
	}
	if len(svc.Fields) != 1 {
		t.Fatalf("字段数 = %d, 想要 1: %+v", len(svc.Fields), svc.Fields)
	}
	return svc.Fields[0]
}

func TestConfigurationFieldDoc(t *testing.T) {
	tests := []struct {
		name string
		src  string
		want ServiceField
	}{
		{
			name: "defaulted type with Texinfo docstring",
			src: `(define-configuration test-configuration
  (host (string "localhost")
        "The @code{host} to bind."))`,
			want: ServiceField{Name: "host", Type: "string", Default: `"localhost"`, HasDefault: true, Doc: "The @code{host} to bind."},
		},
		{
			name: "bare type with multiline docstring",
			src: `(define-configuration test-configuration
  (port integer
        "The port to listen on.\n\nZero picks a free @code{port}."))`,
			want: ServiceField{Name: "port", Type: "integer", Doc: "The port to listen on.\n\nZero picks a free @code{port}."},
		},
		{
			name: "options around the docstring",
			src: `(define-configuration test-configuration
  (token (string "")
         (sanitizer trim-token)
         "The @code{token} to send."
         (serializer serialize-token)))`,
			want: ServiceField{Name: "token", Type: "string", Default: `""`, HasDefault: true, Doc: "The @code{token} to send."},
		},
		{
			name: "no docstring",
			src: `(define-configuration test-configuration
  (flag maybe-boolean))`,
			want: ServiceField{Name: "flag", Type: "maybe-boolean"},
		},
		{
			name: "options but no docstring",
			src: `(define-configuration test-configuration
  (raw (string "x") (serializer identity)))`,
			want: ServiceField{Name: "raw", Type: "string", Default: `"x"`, HasDefault: true},
		},
		{
			name: "define-record-type* carries no docstring",
			src: `(define-record-type* <test-configuration>
  test-configuration make-test-configuration
  test-configuration?
  (package test-configuration-package (default openssh)))`,
			want: ServiceField{Name: "package", Default: "openssh", HasDefault: true, Opaque: true},
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			if got := parseServiceField(t, tc.src); !reflect.DeepEqual(got, tc.want) {
				t.Fatalf("字段 = %+v, 想要 %+v", got, tc.want)
			}
		})
	}
}

func TestServiceFieldDocJSONRoundTrip(t *testing.T) {
	field := ServiceField{
		Name:       "host",
		Default:    `"localhost"`,
		Type:       "string",
		HasDefault: true,
		Doc:        "The @code{host} to bind.",
	}
	data, err := json.Marshal(field)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), `"doc":"The @code{host} to bind."`) {
		t.Fatalf("JSON 缺 doc: %s", data)
	}
	var back ServiceField
	if err := json.Unmarshal(data, &back); err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(back, field) {
		t.Fatalf("JSON 往返 = %+v, 想要 %+v", back, field)
	}

	path := filepath.Join(t.TempDir(), "index.json")
	want := &Index{
		Channel:  "mini",
		Services: []Service{{Name: "demo", Fields: []ServiceField{field}}},
	}
	if err := writeIndex(path, want); err != nil {
		t.Fatal(err)
	}
	got, ok := readIndex(path)
	if !ok {
		t.Fatal("readIndex 失败")
	}
	if !reflect.DeepEqual(got.Services, want.Services) {
		t.Fatalf("索引往返 services = %+v, 想要 %+v", got.Services, want.Services)
	}

	empty, err := json.Marshal(ServiceField{Name: "extra"})
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(empty), `"doc"`) {
		t.Fatalf("空 Doc 应被 omitempty 省略: %s", empty)
	}
}

func findPackage(t *testing.T, idx *Index, name string) Package {
	t.Helper()
	for _, pkg := range idx.Packages {
		if pkg.Name == name {
			return pkg
		}
	}
	t.Fatalf("没有包 %q", name)
	return Package{}
}

func findService(t *testing.T, idx *Index, name string) Service {
	t.Helper()
	for _, svc := range idx.Services {
		if svc.Name == name {
			return svc
		}
	}
	t.Fatalf("没有服务 %q", name)
	return Service{}
}

func findField(t *testing.T, fields []ServiceField, name string) ServiceField {
	t.Helper()
	for _, field := range fields {
		if field.Name == name {
			return field
		}
	}
	t.Fatalf("没有字段 %q", name)
	return ServiceField{}
}

func cacheFiles(t *testing.T, dir string) []string {
	t.Helper()
	entries, err := os.ReadDir(dir)
	if err != nil {
		t.Fatal(err)
	}
	var names []string
	for _, entry := range entries {
		if !entry.IsDir() {
			names = append(names, entry.Name())
		}
	}
	return names
}

func copyTree(t *testing.T, src, dst string) {
	t.Helper()
	err := filepath.WalkDir(src, func(path string, entry os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(src, path)
		if err != nil {
			return err
		}
		target := filepath.Join(dst, rel)
		if entry.IsDir() {
			return os.MkdirAll(target, 0o755)
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		return os.WriteFile(target, data, 0o644)
	})
	if err != nil {
		t.Fatal(err)
	}
}

func TestBuildForUsesRequestedAliasForEveryEntry(t *testing.T) {
	cache := t.TempDir()
	checkout := miniCheckout(t)
	first, err := BuildFor(t.Context(), checkout, "first", cache)
	if err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		commit string
		alias  string
	}{
		{checkout.Commit, "second"},
		{"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "third"},
	} {
		checkout.Commit = tc.commit
		idx, err := BuildFor(t.Context(), checkout, tc.alias, cache)
		if err != nil {
			t.Fatal(err)
		}
		if idx.Commit == first.Commit && !idx.BuiltAt.Equal(first.BuiltAt) {
			t.Error("changing the alias reparsed the same commit")
		}
		pkg, svc := findPackage(t, idx, "alpha"), findService(t, idx, "demo")
		if idx.Channel != tc.alias || pkg.Channel != tc.alias || svc.Channel != tc.alias {
			t.Errorf("alias %s: index %s, package %s, service %s", tc.alias, idx.Channel, pkg.Channel, svc.Channel)
		}
	}
}

func TestCleanupPreservesConcurrentBuild(t *testing.T) {
	cache := t.TempDir()
	checkout := miniCheckout(t)
	seed, err := Build(t.Context(), checkout, cache)
	if err != nil {
		t.Fatal(err)
	}
	slow := *seed
	slow.Commit = "slow"
	target := filepath.Join(cache, cacheFileName(slow.URL, slow.Commit))
	_, obsolete := previousIndex(cache, slow.URL, target)

	checkout.Commit = "concurrent"
	if _, err := Build(t.Context(), checkout, cache); err != nil {
		t.Fatal(err)
	}
	if err := writeIndex(target, &slow); err != nil {
		t.Fatal(err)
	}
	obsolete.remove()
	concurrent := filepath.Join(cache, cacheFileName(checkout.URL, checkout.Commit))
	if _, err := os.Stat(concurrent); err != nil {
		t.Fatalf("concurrent build lost its cache: %v", err)
	}
}
