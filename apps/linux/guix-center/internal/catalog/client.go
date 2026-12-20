// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package catalog

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/atomicfile"
	"github.com/shinebreaker/guix-center/internal/errs"
)

const (
	defaultTimeout = 8 * time.Second
	defaultTTL     = 24 * time.Hour
	defaultLimit   = 20
	cacheDisabled  = time.Duration(-1)
)

type roundTripperFunc func(*http.Request) (*http.Response, error)

func (f roundTripperFunc) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }

func newClient(base string, cache *Cache, timeout time.Duration) *Client {
	base = strings.TrimSpace(base)
	if base == "" {
		base = DefaultBase
	}
	base = strings.TrimRight(base, "/")
	if timeout <= 0 {
		timeout = defaultTimeout
	}
	cacheValue := Cache{TTL: cacheDisabled}
	if cache != nil {
		cacheValue = *cache
	}
	client := &Client{
		base:    base,
		cache:   cacheValue,
		timeout: timeout,
	}
	transport := http.DefaultTransport.(*http.Transport).Clone()
	transport.Proxy = func(req *http.Request) (*url.URL, error) {
		if client.proxy != nil {
			u, err := client.proxy()
			if err != nil {
				return nil, err
			}
			if u != nil {
				return u, nil
			}
		}
		return http.ProxyFromEnvironment(req)
	}
	client.http = &http.Client{Timeout: timeout, Transport: transport}
	return client
}

type packageJSON struct {
	Name        string `json:"name"`
	Version     string `json:"version"`
	Synopsis    string `json:"synopsis"`
	Description string `json:"description"`
	Channel     string `json:"channel"`
	Module      string `json:"module"`
	File        string `json:"file"`
	URL         string `json:"url"`
	Homepage    string `json:"homepage"`
	Licenses    string `json:"licenses"`
	Inputs      string `json:"inputs"`
	BuildSystem string `json:"buildSystem"`
}

type serviceJSON struct {
	Name        string `json:"name"`
	Channel     string `json:"channel"`
	Module      string `json:"module"`
	File        string `json:"file"`
	URL         string `json:"url"`
	Description string `json:"description"`
}

type channelJSON struct {
	Name                string `json:"name"`
	URL                 string `json:"url"`
	Branch              string `json:"branch"`
	Commit              string `json:"commit"`
	PackagesCount       int    `json:"packagesCount"`
	ServicesCount       int    `json:"servicesCount"`
	SubscriptionSnippet string `json:"subscriptionSnippet"`
}

func searchPackages(c *Client, ctx context.Context, query string, page, limit int) (Page[Package], error) {
	page, limit = normalizePage(page, limit)
	data, err := c.get(ctx, "packages", query, page, limit)
	if err != nil {
		return Page[Package]{}, err
	}
	var items []packageJSON
	if err := json.Unmarshal(data, &items); err != nil {
		return Page[Package]{}, fmt.Errorf("%w: 解析软件包响应: %v", ErrUpstream, err)
	}
	out := make([]Package, 0, len(items))
	for _, item := range items {
		out = append(out, Package{
			Name:        item.Name,
			Version:     item.Version,
			Synopsis:    StripTexinfo(item.Synopsis),
			Description: StripTexinfo(item.Description),
			Channel:     item.Channel,
			Module:      item.Module,
			File:        item.File,
			URL:         item.URL,
			Homepage:    item.Homepage,
			Licenses:    stripMarkdownLinks(item.Licenses),
			Inputs:      item.Inputs,
			BuildSystem: item.BuildSystem,
		})
	}
	return Page[Package]{Items: out, HasMore: len(items) == limit}, nil
}

func searchServices(c *Client, ctx context.Context, query string, page, limit int) (Page[Service], error) {
	page, limit = normalizePage(page, limit)
	data, err := c.get(ctx, "services", query, page, limit)
	if err != nil {
		return Page[Service]{}, err
	}
	var items []serviceJSON
	if err := json.Unmarshal(data, &items); err != nil {
		return Page[Service]{}, fmt.Errorf("%w: 解析服务响应: %v", ErrUpstream, err)
	}
	out := make([]Service, 0, len(items))
	for _, item := range items {
		out = append(out, Service{
			Name:        item.Name,
			Channel:     item.Channel,
			Module:      item.Module,
			File:        item.File,
			URL:         item.URL,
			Description: StripTexinfo(item.Description),
		})
	}
	return Page[Service]{Items: out, HasMore: len(items) == limit}, nil
}

func searchChannels(c *Client, ctx context.Context, query string, page, limit int) (Page[Channel], error) {
	page, limit = normalizePage(page, limit)
	data, err := c.get(ctx, "channels", query, page, limit)
	if err != nil {
		return Page[Channel]{}, err
	}
	var items []channelJSON
	if err := json.Unmarshal(data, &items); err != nil {
		return Page[Channel]{}, fmt.Errorf("%w: 解析频道响应: %v", ErrUpstream, err)
	}
	out := make([]Channel, 0, len(items))
	for _, item := range items {
		out = append(out, Channel{
			Name:                item.Name,
			URL:                 item.URL,
			Branch:              item.Branch,
			Commit:              item.Commit,
			PackagesCount:       item.PackagesCount,
			ServicesCount:       item.ServicesCount,
			SubscriptionSnippet: item.SubscriptionSnippet,
		})
	}
	return Page[Channel]{Items: out, HasMore: len(items) == limit}, nil
}

func normalizePage(page, limit int) (int, int) {
	if page < 1 {
		page = 1
	}
	if limit < 1 {
		limit = defaultLimit
	}
	return page, limit
}

func (c *Client) get(ctx context.Context, kind, query string, page, limit int) ([]byte, error) {
	query = strings.TrimSpace(query)
	if query == "" {
		return nil, fmt.Errorf("%w: 搜索词为空", errs.ErrValidation)
	}
	key := cacheKey(kind, query, page, limit)
	if data, ok := c.readCache(key); ok {
		return data, nil
	}

	u := c.base + "/" + kind + "?" + url.Values{
		"search": []string{query},
		"page":   []string{strconv.Itoa(page)},
		"limit":  []string{strconv.Itoa(limit)},
	}.Encode()
	body, err := c.getWithRetry(ctx, u)
	if err != nil {
		return nil, err
	}
	c.writeCache(key, body)
	return body, nil
}

// getWithRetry 遵循与部署同一个网络重试预算：传输错误与 5xx/429 重试，
// 4xx 与 200 一次即终——客户端错误重复多少次都是同一个回答。
// 退避短于部署（秒级），在线目录是交互路径，人等在那里。
func (c *Client) getWithRetry(ctx context.Context, u string) ([]byte, error) {
	retries := 0
	if c.retries != nil {
		retries = c.retries()
	}
	if retries < 0 {
		retries = 0
	}
	var lastErr error
	for attempt := 0; ; attempt++ {
		if attempt > 0 {
			wait := retryBackoff(attempt)
			if c.backoff != nil {
				wait = c.backoff(attempt)
			}
			if err := sleepCtx(ctx, wait); err != nil {
				return nil, err
			}
		}
		body, retryable, err := c.getOnce(ctx, u)
		if err == nil {
			return body, nil
		}
		lastErr = err
		if !retryable || attempt >= retries || ctx.Err() != nil {
			return nil, lastErr
		}
	}
}

// getOnce 发一轮请求；retryable 标记这轮失败值不值得再来一次。
func (c *Client) getOnce(ctx context.Context, u string) (body []byte, retryable bool, err error) {
	if c.proxy != nil {
		if _, err := c.proxy(); err != nil {
			return nil, false, fmt.Errorf("%w: %w", ErrUpstream, err)
		}
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u, nil)
	if err != nil {
		return nil, false, fmt.Errorf("%w: %w", ErrUpstream, err)
	}
	req.Header.Set("User-Agent", "guix-center/0.1")
	resp, err := c.http.Do(req)
	if err != nil {
		// 上下文取消不重试：用户关掉了，不是网络的错。
		if ctx.Err() != nil {
			return nil, false, fmt.Errorf("%w: %w", ErrUpstream, err)
		}
		return nil, true, fmt.Errorf("%w: %w", ErrUpstream, err)
	}
	defer resp.Body.Close()
	body, err = io.ReadAll(resp.Body)
	if err != nil {
		return nil, true, fmt.Errorf("%w: %w", ErrUpstream, err)
	}
	if resp.StatusCode == http.StatusOK {
		return body, false, nil
	}
	if resp.StatusCode == http.StatusTooManyRequests || resp.StatusCode >= 500 {
		return nil, true, fmt.Errorf("%w: HTTP %s", ErrUpstream, resp.Status)
	}
	return nil, false, fmt.Errorf("%w: HTTP %s", ErrUpstream, resp.Status)
}

// retryBackoff 在线目录的退避：1、2、4 秒封顶 8 秒，交互路径等不起部署级时长。
func retryBackoff(attempt int) time.Duration {
	wait := time.Second << uint(attempt-1)
	if wait > 8*time.Second {
		wait = 8 * time.Second
	}
	return wait
}

func sleepCtx(ctx context.Context, wait time.Duration) error {
	if wait <= 0 {
		return nil
	}
	timer := time.NewTimer(wait)
	defer timer.Stop()
	select {
	case <-ctx.Done():
		return ctx.Err()
	case <-timer.C:
		return nil
	}
}

func cacheKey(kind, query string, page, limit int) string {
	sum := sha256.Sum256([]byte(kind + "\x00" + query + "\x00" + strconv.Itoa(page) + "\x00" + strconv.Itoa(limit)))
	return hex.EncodeToString(sum[:])
}

func (c *Client) cacheDir() (string, error) {
	if c.cache.TTL == cacheDisabled {
		return "", os.ErrNotExist
	}
	if strings.TrimSpace(c.cache.Dir) != "" {
		return c.cache.Dir, nil
	}
	dir, err := os.UserCacheDir()
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "guix-center", "catalog"), nil
}

func (c *Client) cacheTTL() time.Duration {
	if c.cache.TTL == 0 {
		return defaultTTL
	}
	return c.cache.TTL
}

func (c *Client) readCache(key string) ([]byte, bool) {
	dir, err := c.cacheDir()
	if err != nil {
		return nil, false
	}
	path := filepath.Join(dir, key+".json")
	info, err := os.Stat(path)
	if err != nil {
		return nil, false
	}
	if ttl := c.cacheTTL(); time.Since(info.ModTime()) > ttl {
		return nil, false
	}
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, false
	}
	var probe []json.RawMessage
	if err := json.Unmarshal(data, &probe); err != nil {
		return nil, false
	}
	return data, true
}

func (c *Client) writeCache(key string, data []byte) {
	dir, err := c.cacheDir()
	if err != nil {
		return
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return
	}
	_ = atomicfile.WriteFile(filepath.Join(dir, key+".json"), data, 0o644)
}

func setRetries(c *Client, retries func() int, backoff func(attempt int) time.Duration) {
	c.retries = retries
	c.backoff = backoff
}
