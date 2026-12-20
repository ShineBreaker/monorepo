// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

const defaultSourceTimeout = 5 * time.Second

type sources struct {
	generations    func(context.Context, Layer) ([]Generation, error)
	channels       func(context.Context) ([]ChannelCommit, error)
	installed      func(context.Context, string) ([]InstalledPackage, error)
	freeSpace      func() (uint64, error)
	params         func() Params
	userServices   func(context.Context) ([]Service, error)
	systemServices func(context.Context, Runner) ([]Service, error)
	powerProfile   func(context.Context) (string, error)
}

var defaultSources = sources{
	generations:    generations,
	channels:       channels,
	installed:      installed,
	freeSpace:      freeSpace,
	params:         readParams,
	userServices:   userServices,
	systemServices: systemServicesOf,
	powerProfile:   powerProfile,
}

type directRunner struct{}

func (directRunner) Run(ctx context.Context, argv []string) ([]byte, error) {
	return runCommand(ctx, argv...)
}

func collect(ctx context.Context, opts Options) *Snapshot {
	return collectWith(ctx, opts, defaultSources, directRunner{})
}

func collectWith(ctx context.Context, opts Options, src sources, runner Runner) *Snapshot {
	if ctx == nil {
		ctx = context.Background()
	}
	timeout := opts.Timeout
	if timeout <= 0 {
		timeout = defaultSourceTimeout
	}
	profiles := normalizeProfiles(opts.Profiles)
	snapshot := &Snapshot{
		CollectedAt: time.Now(),
		Profiles:    profiles,
		Installed:   make(map[string][]InstalledPackage),
		Errors:      make(map[string]error),
	}
	if fileExists(defaultSystemConfig) {
		snapshot.SystemConfig = defaultSystemConfig
	}
	if home, err := os.UserHomeDir(); err == nil {
		homeConfig := filepath.Join(home, ".guix-home", "configuration.scm")
		if fileExists(homeConfig) {
			snapshot.HomeConfig = homeConfig
		}
	}

	var wg sync.WaitGroup
	var mu sync.Mutex
	record := func(name string, err error) {
		if err == nil {
			return
		}
		mu.Lock()
		snapshot.Errors[name] = err
		mu.Unlock()
	}
	run := func(name string, fn func(context.Context) error) {
		wg.Add(1)
		go func() {
			defer wg.Done()
			cctx, cancel := context.WithTimeout(ctx, timeout)
			defer cancel()
			record(name, fn(cctx))
		}()
	}

	if src.generations != nil {
		run("system-generations", func(cctx context.Context) error {
			generations, err := src.generations(cctx, System)
			if err == nil {
				snapshot.System = generations
			}
			return err
		})
		run("home-generations", func(cctx context.Context) error {
			generations, err := src.generations(cctx, Home)
			if err == nil {
				snapshot.Home = generations
			}
			return err
		})
	}
	if src.channels != nil {
		run("channels", func(cctx context.Context) error {
			channels, err := src.channels(cctx)
			if err == nil {
				snapshot.Channels = channels
			}
			return err
		})
	}
	if src.freeSpace != nil {
		run("free-space", func(context.Context) error {
			free, err := src.freeSpace()
			if err == nil {
				snapshot.FreeBytes = free
			}
			return err
		})
	}
	if src.params != nil {
		run("params", func(context.Context) error {
			snapshot.Params = src.params()
			return nil
		})
	}
	if src.userServices != nil {
		run("user-services", func(cctx context.Context) error {
			services, err := src.userServices(cctx)
			if err == nil {
				mu.Lock()
				snapshot.Services = append(snapshot.Services, services...)
				mu.Unlock()
			}
			return err
		})
	}
	if opts.SystemServices && src.systemServices != nil {
		if runner == nil {
			runner = directRunner{}
		}
		run("system-services", func(cctx context.Context) error {
			services, err := src.systemServices(cctx, runner)
			if err != nil {
				return err
			}
			mu.Lock()
			snapshot.Services = append(snapshot.Services, services...)
			mu.Unlock()
			return nil
		})
	}
	if src.powerProfile != nil {
		run("power-profile", func(cctx context.Context) error {
			profile, err := src.powerProfile(cctx)
			if err == nil {
				snapshot.PowerProfile = profile
			}
			return err
		})
	}
	if src.installed != nil {
		for _, profile := range profiles {
			profile := profile
			run("installed:"+profile, func(cctx context.Context) error {
				packages, err := src.installed(cctx, profile)
				if err != nil {
					return err
				}
				mu.Lock()
				snapshot.Installed[profile] = packages
				mu.Unlock()
				return nil
			})
		}
	}
	wg.Wait()
	return snapshot
}

func defaultProfiles() []string {
	home, err := os.UserHomeDir()
	if err != nil {
		return []string{"/run/current-system/profile"}
	}
	return []string{
		filepath.Join(home, ".guix-home", "profile"),
		filepath.Join(home, ".guix-profile"),
		"/run/current-system/profile",
	}
}

func normalizeProfiles(profiles []string) []string {
	if len(profiles) == 0 {
		profiles = defaultProfiles()
	}
	home, _ := os.UserHomeDir()
	seen := make(map[string]bool)
	out := make([]string, 0, len(profiles))
	for _, profile := range profiles {
		profile = strings.TrimSpace(profile)
		if profile == "" {
			continue
		}
		if home != "" {
			if profile == "~" {
				profile = home
			} else if strings.HasPrefix(profile, "~/") {
				profile = filepath.Join(home, profile[2:])
			}
		}
		if seen[profile] {
			continue
		}
		seen[profile] = true
		out = append(out, profile)
	}
	return out
}

func fileExists(path string) bool {
	_, err := os.Stat(path)
	return err == nil
}
