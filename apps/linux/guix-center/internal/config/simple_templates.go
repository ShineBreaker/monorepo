// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import "github.com/shinebreaker/guix-center/internal/errs"

func (m *Model) planSimpleService(collID string, spec SimpleServiceSpec) (SimpleServicePlan, error) {
	return SimpleServicePlan{}, errs.ErrNotImplemented
}

func (m *Model) findEnvVarsService(layer Layer) (string, int, bool) {
	return "", 0, false
}
