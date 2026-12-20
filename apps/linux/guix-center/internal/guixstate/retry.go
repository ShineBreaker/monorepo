// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import "strings"

// networkMarks 是 guix 与底层下载器在网络故障时写进输出的片段。
// 外部命令以 LC_ALL=C 运行，这些片段稳定；只对片段匹配，不匹配退出码，
// 因为编译错误与网络故障一样是非零退出。
var networkMarks = []string{
	"download failed",
	"failed to download",
	"Couldn't connect to server",
	"couldn't connect to server",
	"Connection refused",
	"connection reset",
	"Connection timed out",
	"connection timed out",
	"Network is unreachable",
	"network is unreachable",
	"no route to host",
	"No route to host",
	"Temporary failure in name resolution",
	"temporary failure in name resolution",
	"Could not resolve host",
	"could not resolve host",
	"The TLS connection was non-properly terminated",
	"GnuTLS error",
	"gnutls-error",
	"software caused connection abort",
	"TLS certificate error",
	"X.509 certificate",
	"host name lookup error",
	"TLS error in procedure",
}

// IsNetworkFailure reports whether command output carries a network
// failure mark: the download or the connection broke, which is the one
// failure class worth retrying. Everything else—compile errors, missing
// packages, hash mismatches—repeats deterministically and must not burn
// retry budget. The output need only be the tail; marks are single lines.
func IsNetworkFailure(output string) bool {
	for _, mark := range networkMarks {
		if strings.Contains(output, mark) {
			return true
		}
	}
	return false
}
