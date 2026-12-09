// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import "github.com/shinebreaker/guix-center/internal/errs"

// findEmbeddedHomeEnvironments inspects system environments for
// (service guix-home-service-type …) entries and surfaces referenced
// home-environment definitions as embedded Home environments.
func findEmbeddedHomeEnvironments(m *Model, envs []*environment) []*environment {
	return nil
}

// inferInheritedCollections projects environment-level collections inherited
// through (operating-system (inherit <sym>) …) chains up to 3 hops.
func inferInheritedCollections(m *Model, envs []*environment) {}

// inferInheritedFields projects system fields inherited through
// (operating-system (inherit <sym>) …) chains up to 3 hops.
func inferInheritedFields(m *Model, envs []*environment) {}

func (m *Model) overrideInheritedField(fieldID, value string) ([]Change, error) {
	return nil, errs.ErrNotImplemented
}
