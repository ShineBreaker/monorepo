// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import "testing"

func TestIsNetworkFailure(t *testing.T) {
	cases := []struct {
		name   string
		output string
		want   bool
	}{
		{"下载失败", `download failed "https://github.com/x/y.deb" 404 "Not Found"`, true},
		{"下载器失败", `failed to download "/gnu/store/abc-x.deb" from "https://example.com/x.deb"`, true},
		{"连接重置", "guix pull: error: connection reset by peer", true},
		{"DNS 失败", "Temporary failure in name resolution", true},
		{"TLS 中断", "The TLS connection was non-properly terminated", true},
		{"DNS 失败消息", "host name lookup error: Name or service not known", true},
		{"TLS 失败消息", "TLS error in procedure 'http-fetch': Error in the pull function", true},
		{"编译错误不是网络故障", "guix system: error: antigravity: unknown package", false},
		{"哈希不匹配不是网络故障", "sha256 hash mismatch for /gnu/store/abc: expected 1xx actual 2yy", false},
		{"普通失败不是网络故障", "guix system: error: failed to load 'config.scm'", false},
		{"空输出", "", false},
	}
	for _, c := range cases {
		if got := IsNetworkFailure(c.output); got != c.want {
			t.Errorf("%s: IsNetworkFailure = %v, want %v", c.name, got, c.want)
		}
	}
}
