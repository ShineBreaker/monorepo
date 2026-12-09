package catalog

import (
	"bytes"
	"context"
	"errors"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
)

func readTestdata(t *testing.T, name string) []byte {
	t.Helper()
	data, err := os.ReadFile(filepath.Join("testdata", name))
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func okResponse(data []byte) *http.Response {
	return &http.Response{
		StatusCode: http.StatusOK,
		Status:     "200 OK",
		Header:     make(http.Header),
		Body:       io.NopCloser(bytes.NewReader(data)),
	}
}

func TestSearchPackages(t *testing.T) {
	data := readTestdata(t, "packages.json")
	var calls atomic.Int32
	c := New("https://example.test/api", &Cache{Dir: t.TempDir()}, time.Second)
	c.http.Transport = roundTripperFunc(func(r *http.Request) (*http.Response, error) {
		calls.Add(1)
		if r.URL.Path != "/api/packages" {
			t.Errorf("path = %q", r.URL.Path)
		}
		if got := r.URL.Query().Get("search"); got != "ripgrep" {
			t.Errorf("search = %q", got)
		}
		if got := r.URL.Query().Get("page"); got != "1" {
			t.Errorf("page = %q", got)
		}
		return okResponse(data), nil
	})

	page, err := c.SearchPackages(context.Background(), "  ripgrep  ", 1, 2)
	if err != nil {
		t.Fatal(err)
	}
	if calls.Load() != 1 {
		t.Fatalf("calls = %d, want 1", calls.Load())
	}
	if len(page.Items) != 2 {
		t.Fatalf("items = %d, want 2", len(page.Items))
	}
	if !page.HasMore {
		t.Error("HasMore = false, want true for a full page")
	}
	first := page.Items[0]
	if first.Name != "ripgrep" || first.Version != "15.1.0" {
		t.Errorf("first = %+v", first)
	}
	if first.Channel != "guix" || first.Module != "gnu packages rust-apps" {
		t.Errorf("channel or module = %+v", first)
	}
	if first.File != "gnu/packages/rust-apps.scm" {
		t.Errorf("file = %q", first.File)
	}
	if first.Homepage != "https://github.com/BurntSushi/ripgrep" {
		t.Errorf("homepage = %q", first.Homepage)
	}
	if first.Licenses != "Unlicense|Expat" {
		t.Errorf("licenses = %q", first.Licenses)
	}
	if first.Inputs != "pcre2@10.42" || first.BuildSystem != "cargo" {
		t.Errorf("inputs/build = %q %q", first.Inputs, first.BuildSystem)
	}
	if strings.Contains(first.Description, "@code") || strings.Contains(first.Synopsis, "@") {
		t.Errorf("Texinfo left in package text: %+v", first)
	}

	again, err := c.SearchPackages(context.Background(), "ripgrep", 1, 2)
	if err != nil {
		t.Fatal(err)
	}
	if calls.Load() != 1 {
		t.Fatalf("cache hit made a request, calls = %d", calls.Load())
	}
	if len(again.Items) != len(page.Items) {
		t.Fatalf("cached items = %d", len(again.Items))
	}

	short, err := c.SearchPackages(context.Background(), "ripgrep", 1, 3)
	if err != nil {
		t.Fatal(err)
	}
	if short.HasMore {
		t.Error("HasMore = true for a page shorter than its limit")
	}
}

func TestSearchServices(t *testing.T) {
	data := readTestdata(t, "services.json")
	c := New("https://example.test/api", nil, time.Second)
	c.http.Transport = roundTripperFunc(func(*http.Request) (*http.Response, error) {
		return okResponse(data), nil
	})
	page, err := c.SearchServices(context.Background(), "openssh", 1, 2)
	if err != nil {
		t.Fatal(err)
	}
	if len(page.Items) != 2 || !page.HasMore {
		t.Fatalf("page = %+v", page)
	}
	first := page.Items[0]
	if first.Name != "openssh" || first.Channel != "guix" {
		t.Errorf("first = %+v", first)
	}
	if first.Module != "gnu services ssh" || first.File != "gnu/services/ssh.scm" {
		t.Errorf("module/file = %q %q", first.Module, first.File)
	}
	if !strings.Contains(first.URL, "gnu/services/ssh.scm#L425") {
		t.Errorf("url = %q", first.URL)
	}
	if first.Description != "Run the OpenSSH secure shell (SSH) server, sshd." {
		t.Errorf("description = %q", first.Description)
	}
}

func TestSearchChannels(t *testing.T) {
	data := readTestdata(t, "channels.json")
	c := New("https://example.test/api", nil, time.Second)
	c.http.Transport = roundTripperFunc(func(*http.Request) (*http.Response, error) {
		return okResponse(data), nil
	})
	page, err := c.SearchChannels(context.Background(), "guix", 1, 3)
	if err != nil {
		t.Fatal(err)
	}
	if len(page.Items) != 3 || !page.HasMore {
		t.Fatalf("page = %+v", page)
	}
	first := page.Items[0]
	if first.Name != "loftix" || first.Branch != "main" {
		t.Errorf("first = %+v", first)
	}
	if first.Commit != "43a6809b60e954d62505e6d2b3bdc26be81a6c7d" {
		t.Errorf("commit = %q", first.Commit)
	}
	if first.PackagesCount != 94 || first.ServicesCount != 0 {
		t.Errorf("counts = %d %d", first.PackagesCount, first.ServicesCount)
	}
	if !strings.Contains(first.SubscriptionSnippet, "(name 'loftix)") {
		t.Errorf("snippet = %q", first.SubscriptionSnippet)
	}
}

func TestSearchCacheExpiry(t *testing.T) {
	data := readTestdata(t, "packages.json")
	var calls atomic.Int32
	dir := t.TempDir()
	c := New("https://example.test/api", &Cache{Dir: dir}, time.Second)
	c.http.Transport = roundTripperFunc(func(*http.Request) (*http.Response, error) {
		calls.Add(1)
		return okResponse(data), nil
	})
	if _, err := c.SearchPackages(context.Background(), "ripgrep", 1, 2); err != nil {
		t.Fatal(err)
	}
	files, err := filepath.Glob(filepath.Join(dir, "*.json"))
	if err != nil {
		t.Fatal(err)
	}
	if len(files) != 1 {
		t.Fatalf("cache files = %v", files)
	}
	old := time.Now().Add(-25 * time.Hour)
	if err := os.Chtimes(files[0], old, old); err != nil {
		t.Fatal(err)
	}
	if _, err := c.SearchPackages(context.Background(), "ripgrep", 1, 2); err != nil {
		t.Fatal(err)
	}
	if calls.Load() != 2 {
		t.Fatalf("calls = %d, want 2 after expiry", calls.Load())
	}
}

func TestSearchWithoutCache(t *testing.T) {
	data := readTestdata(t, "packages.json")
	var calls atomic.Int32
	c := New("https://example.test/api", nil, time.Second)
	c.http.Transport = roundTripperFunc(func(*http.Request) (*http.Response, error) {
		calls.Add(1)
		return okResponse(data), nil
	})
	for i := 0; i < 2; i++ {
		if _, err := c.SearchPackages(context.Background(), "ripgrep", 1, 2); err != nil {
			t.Fatal(err)
		}
	}
	if calls.Load() != 2 {
		t.Fatalf("calls = %d, want 2", calls.Load())
	}
}

func TestSearchErrors(t *testing.T) {
	t.Run("empty query", func(t *testing.T) {
		c := New("https://example.test/api", nil, time.Second)
		_, err := c.SearchPackages(context.Background(), " \t ", 1, 20)
		if !errors.Is(err, errs.ErrValidation) {
			t.Fatalf("err = %v", err)
		}
	})
	t.Run("upstream status", func(t *testing.T) {
		c := New("https://example.test/api", nil, time.Second)
		c.http.Transport = roundTripperFunc(func(*http.Request) (*http.Response, error) {
			return &http.Response{
				StatusCode: http.StatusServiceUnavailable,
				Status:     "503 Service Unavailable",
				Header:     make(http.Header),
				Body:       io.NopCloser(strings.NewReader("down")),
			}, nil
		})
		_, err := c.SearchPackages(context.Background(), "ripgrep", 1, 20)
		if !errors.Is(err, ErrUpstream) {
			t.Fatalf("err = %v", err)
		}
	})
	t.Run("bad json", func(t *testing.T) {
		c := New("https://example.test/api", nil, time.Second)
		c.http.Transport = roundTripperFunc(func(*http.Request) (*http.Response, error) {
			return okResponse([]byte("{")), nil
		})
		_, err := c.SearchPackages(context.Background(), "ripgrep", 1, 20)
		if !errors.Is(err, ErrUpstream) {
			t.Fatalf("err = %v", err)
		}
	})
}

func TestNewDefaults(t *testing.T) {
	c := New("", nil, 0)
	if c.base != DefaultBase {
		t.Errorf("base = %q", c.base)
	}
	if c.timeout != 8*time.Second {
		t.Errorf("timeout = %v", c.timeout)
	}
	if c.http.Timeout != 8*time.Second {
		t.Errorf("http timeout = %v", c.http.Timeout)
	}
}

// 传输错误重试：前两次连接失败，第三次成功；Retries=2 预算内拿下。
func TestGetRetriesTransportError(t *testing.T) {
	data := readTestdata(t, "packages.json")
	var calls atomic.Int32
	c := New("https://example.test/api", nil, time.Second)
	c.SetRetries(func() int { return 2 }, func(int) time.Duration { return 0 })
	c.http.Transport = roundTripperFunc(func(r *http.Request) (*http.Response, error) {
		if calls.Add(1) < 3 {
			return nil, errors.New("connection refused")
		}
		return okResponse(data), nil
	})
	page, err := c.SearchPackages(context.Background(), "ripgrep", 1, 2)
	if err != nil {
		t.Fatal(err)
	}
	if calls.Load() != 3 {
		t.Errorf("calls = %d, want 3", calls.Load())
	}
	if len(page.Items) != 2 {
		t.Errorf("items = %d, want 2", len(page.Items))
	}
}

// 5xx 重试，4xx 一次即终，预算耗尽报错。
func TestGetRetryClassification(t *testing.T) {
	cases := []struct {
		name      string
		status    int
		transport error
		wantCalls int32
	}{
		{"500 重试耗尽", 500, nil, 3},
		{"429 重试耗尽", 429, nil, 3},
		{"404 不重试", 404, nil, 1},
		{"传输错误耗尽", 0, errors.New("reset"), 3},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			var calls atomic.Int32
			client := New("https://example.test/api", nil, time.Second)
			client.SetRetries(func() int { return 2 }, func(int) time.Duration { return 0 })
			client.http.Transport = roundTripperFunc(func(r *http.Request) (*http.Response, error) {
				calls.Add(1)
				if c.transport != nil {
					return nil, c.transport
				}
				return &http.Response{StatusCode: c.status, Status: "x", Header: make(http.Header), Body: io.NopCloser(bytes.NewReader(nil)), Request: r}, nil
			})
			if _, err := client.SearchPackages(context.Background(), "ripgrep", 1, 2); err == nil {
				t.Fatal("失败场景应当报错")
			}
			if calls.Load() != c.wantCalls {
				t.Errorf("calls = %d, want %d", calls.Load(), c.wantCalls)
			}
		})
	}
}

// Retries=0 不重试；未接线（nil）也不重试。
func TestGetZeroRetries(t *testing.T) {
	for _, name := range []string{"显式零", "未接线"} {
		var calls atomic.Int32
		c := New("https://example.test/api", nil, time.Second)
		if name == "显式零" {
			c.SetRetries(func() int { return 0 }, func(int) time.Duration { return 0 })
		}
		c.http.Transport = roundTripperFunc(func(r *http.Request) (*http.Response, error) {
			calls.Add(1)
			return nil, errors.New("connection refused")
		})
		if _, err := c.SearchPackages(context.Background(), "ripgrep", 1, 2); err == nil {
			t.Fatalf("%s: 失败场景应当报错", name)
		}
		if calls.Load() != 1 {
			t.Errorf("%s: calls = %d, want 1", name, calls.Load())
		}
	}
}
