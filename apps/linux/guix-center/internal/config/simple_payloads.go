// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// simpleServicePayloadOf parses common non-record service payloads such as
// guix-extension, shepherd-timer, hosts-service-type, profile-service-type,
// udev-rules-service and extra-special-file.
func simpleServicePayloadOf(src *sexp.Source, entry *sexp.Node) *ServiceConfig {
	return nil
}

func (m *Model) addServiceHost(collID string, index int, ip, canonical string, aliases []string) ([]Change, error) {
	return nil, errs.ErrNotImplemented
}

func (m *Model) removeServiceHost(collID string, index, hostIndex int) ([]Change, error) {
	return nil, errs.ErrNotImplemented
}

func (m *Model) addGuixSubstituteURL(collID string, index int, url string) ([]Change, error) {
	return nil, errs.ErrNotImplemented
}

func (m *Model) removeGuixSubstituteURL(collID string, index, urlIndex int) ([]Change, error) {
	return nil, errs.ErrNotImplemented
}

func (m *Model) setSpecialFilePath(collID string, index int, path string) ([]Change, error) {
	return nil, errs.ErrNotImplemented
}
