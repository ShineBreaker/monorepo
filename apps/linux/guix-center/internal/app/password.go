// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"slices"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/priv"
)

// PasswordRequest identifies the job prompt shown by the window.
type PasswordRequest struct {
	priv.Prompt
	reply chan string
}

// PasswordRequest returns the oldest pending prompt, or nil when the queue is empty.
func (a *App) PasswordRequest() *PasswordRequest {
	a.mu.Lock()
	defer a.mu.Unlock()
	if len(a.passwordRequests) == 0 {
		return nil
	}
	return a.passwordRequests[0]
}

// AnswerPassword answers the displayed prompt once. The empty password dismisses it.
func (a *App) AnswerPassword(req *PasswordRequest, password string) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if len(a.passwordRequests) == 0 || a.passwordRequests[0] != req {
		return
	}
	a.passwordRequests = slices.Delete(a.passwordRequests, 0, 1)
	req.reply <- password
}

func (a *App) askPassword(ctx context.Context, prompt priv.Prompt) (string, error) {
	if err := ctx.Err(); err != nil {
		return "", err
	}
	req := &PasswordRequest{Prompt: prompt, reply: make(chan string, 1)}
	a.mu.Lock()
	a.passwordRequests = append(a.passwordRequests, req)
	a.mu.Unlock()
	a.emit(Event{Kind: PasswordNeeded})
	defer a.emit(Event{Kind: PasswordNeeded})
	select {
	case <-ctx.Done():
		a.mu.Lock()
		if i := slices.Index(a.passwordRequests, req); i >= 0 {
			a.passwordRequests = slices.Delete(a.passwordRequests, i, i+1)
		}
		a.mu.Unlock()
		return "", ctx.Err()
	case password := <-req.reply:
		if password == "" {
			return "", errs.ErrElevationDenied
		}
		return password, nil
	}
}
