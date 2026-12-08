package channeldb

import (
	"context"
	"path/filepath"
	"testing"
	"time"
)

func TestDiscoverAtWith(t *testing.T) {
	root := t.TempDir()
	for _, name := range []string{"b-channel", "a-channel", "broken"} {
		if err := mkdir(filepath.Join(root, name)); err != nil {
			t.Fatal(err)
		}
	}
	if err := writeFile(filepath.Join(root, "not-a-dir"), "x"); err != nil {
		t.Fatal(err)
	}

	outputs := map[string]map[string]string{
		"a-channel": {
			"config --get remote.origin.url": "https://example.org/a.git",
			"rev-parse HEAD":                 "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
			"log -1 --format=%ct":            "1700000000\n",
		},
		"b-channel": {
			"config --get remote.origin.url": "https://example.org/b",
			"rev-parse HEAD":                 "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
			"log -1 --format=%ct":            "1710000000",
		},
	}
	run := func(ctx context.Context, dir string, args ...string) (string, error) {
		name := filepath.Base(dir)
		key := joinArgs(args)
		value, ok := outputs[name][key]
		if !ok {
			return "", context.DeadlineExceeded
		}
		return value, nil
	}

	got, err := discoverAtWith(root, run)
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 2 {
		t.Fatalf("checkout 数 = %d, 想要 2: %+v", len(got), got)
	}
	if got[0].URL != "https://example.org/a.git" || got[0].Commit != "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" {
		t.Fatalf("第一个 checkout = %+v", got[0])
	}
	if !got[0].Time.Equal(time.Unix(1700000000, 0)) {
		t.Fatalf("第一个 checkout 时间 = %v", got[0].Time)
	}
	if got[1].URL != "https://example.org/b" {
		t.Fatalf("第二个 checkout = %+v", got[1])
	}
}

func TestDiscoverAtMissingRoot(t *testing.T) {
	got, err := DiscoverAt(filepath.Join(t.TempDir(), "missing"))
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 0 {
		t.Fatalf("checkout 数 = %d, 想要 0", len(got))
	}
}

func TestMatchCheckouts(t *testing.T) {
	checkouts := []Checkout{
		{Dir: "/a", URL: "https://example.org/guix.git"},
		{Dir: "/b", URL: "http://example.org/guix/"},
		{Dir: "/c", URL: "https://example.org/unmatched/"},
	}
	channels := []Channel{
		{Name: "guix", URL: "https://example.org/guix/"},
		{Name: "insecure", URL: "http://example.org/guix"},
		{Name: "missing", URL: "https://example.org/missing.git"},
	}

	matched, unmatchedCheckouts, unmatchedChannels := MatchCheckouts(checkouts, channels)
	if len(matched) != 2 {
		t.Fatalf("配对数 = %d, 想要 2: %+v", len(matched), matched)
	}
	if matched[0].Channel.Name != "guix" || matched[0].Checkout.Dir != "/a" {
		t.Fatalf("第一对 = %+v", matched[0])
	}
	if matched[1].Channel.Name != "insecure" || matched[1].Checkout.Dir != "/b" {
		t.Fatalf("第二对 = %+v", matched[1])
	}
	if len(unmatchedCheckouts) != 1 || unmatchedCheckouts[0].Dir != "/c" {
		t.Fatalf("未匹配 checkout = %+v", unmatchedCheckouts)
	}
	if len(unmatchedChannels) != 1 || unmatchedChannels[0].Name != "missing" {
		t.Fatalf("未匹配频道 = %+v", unmatchedChannels)
	}
}

func TestNormalizeURL(t *testing.T) {
	tests := map[string]string{
		"https://example.org/x.git":  "https://example.org/x",
		"https://example.org/x/":     "https://example.org/x",
		"https://example.org/x.git/": "https://example.org/x",
		"http://example.org/x":       "http://example.org/x",
	}
	for in, want := range tests {
		if got := normalizeURL(in); got != want {
			t.Errorf("normalizeURL(%q) = %q, 想要 %q", in, got, want)
		}
	}
}

// TestCheckoutsDirPrefersV2 Guix 换 blob 过滤检出后写到 checkouts-v2，
// 旧 checkouts 不再更新；两个目录都在时必须选 v2。
func TestCheckoutsDirPrefersV2(t *testing.T) {
	base := t.TempDir()
	t.Setenv("XDG_CACHE_HOME", base)
	legacy := filepath.Join(base, "guix", "checkouts")
	v2 := filepath.Join(base, "guix", "checkouts-v2")

	got, err := checkoutsDir()
	if err != nil {
		t.Fatal(err)
	}
	if got != legacy {
		t.Fatalf("两个目录都不在时应退回 v1，got %q", got)
	}

	if err := mkdir(legacy); err != nil {
		t.Fatal(err)
	}
	if err := mkdir(v2); err != nil {
		t.Fatal(err)
	}
	got, err = checkoutsDir()
	if err != nil {
		t.Fatal(err)
	}
	if got != v2 {
		t.Fatalf("v2 存在时应选 v2，got %q", got)
	}
}
