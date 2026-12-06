// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package guixstate reads the machine as it is: the generations, the
// channels, the installed packages of each profile, the Shepherd
// services, the store's free space and the current system's parameters.
// It only runs read-only commands (guix, herd, df, powerprofilesctl) and
// reads files under /run/current-system and ~/.guix-home; each source is
// collected on its own with its own timeout, and one that fails is
// reported without stopping the others. Commands run with LC_ALL=C so
// their output parses the same on every machine.
package guixstate

import (
	"context"
	"time"
)

// Layer selects the system or the home generations.
type Layer string

const (
	System Layer = "system"
	Home   Layer = "home"
)

// ChannelCommit is one channel of a generation's provenance.
type ChannelCommit struct {
	Name   string
	URL    string
	Branch string
	Commit string
}

// Generation is one generation of a layer.
type Generation struct {
	Layer      Layer
	Number     int
	Time       time.Time
	Label      string // "GNU with Linux 6.x", of system generations
	Kernel     string // the kernel store path of system generations, ""
	ConfigFile string // path of the stored configuration.scm
	Channels   []ChannelCommit
	Current    bool
}

// InstalledPackage is one entry of a profile's manifest.
type InstalledPackage struct {
	Name    string
	Version string
	Output  string
	Profile string // the profile path
}

// Params are the current system's boot parameters, read from
// /run/current-system/parameters.
type Params struct {
	Label           string
	RootDevice      string
	Kernel          string
	KernelArguments []string
	Initrd          string
	Bootloader      string
	Locale          string
	Timezone        string // from /etc/timezone or the configuration, "" when unknown
	HostName        string // from /etc/hostname
}

// Service is one Shepherd service with its state.
type Service struct {
	Layer         Layer
	Name          string
	Status        string // "started", "stopped", "starting", "one-shot", …
	DependsOn     []string
	Documentation string
	Privileged    bool // system services need privilege to read
}

// Snapshot is one collection of the machine's state.
type Snapshot struct {
	CollectedAt  time.Time
	System       []Generation // newest first
	Home         []Generation
	Channels     []ChannelCommit               // of the current guix profile (guix describe)
	SystemConfig string                        // /run/current-system/configuration.scm
	HomeConfig   string                        // ~/.guix-home/configuration.scm
	Installed    map[string][]InstalledPackage // profile path to packages
	Profiles     []string                      // the profiles looked at
	FreeBytes    uint64                        // of the store's file system, from df
	Params       Params
	PowerProfile string // powerprofilesctl get, "" when unavailable
	Services     []Service
	Errors       map[string]error // source name to the error that stopped it
}

// Options tune a collection; the zero value is sensible.
type Options struct {
	Profiles       []string      // profiles to list; default: ~/.guix-home/profile, ~/.guix-profile, /run/current-system/profile
	Timeout        time.Duration // per source, 5 s when 0
	SystemServices bool          // collect system Shepherd services too, which needs privilege; off by default
}

// Collect gathers everything it can within each source's timeout and
// returns it, with Errors naming what failed. ctx bounds the whole.
func Collect(ctx context.Context, opts Options) *Snapshot { return collect(ctx, opts) }

// GenerationsOf returns the collected history of the requested layer, newest first.
func (s *Snapshot) GenerationsOf(layer Layer) []Generation {
	if s != nil {
		switch layer {
		case System:
			return s.System
		case Home:
			return s.Home
		}
	}
	return nil
}

// CurrentGeneration reports the active generation, including after a switch to an older one.
func (s *Snapshot) CurrentGeneration(layer Layer) (Generation, bool) {
	for _, g := range s.GenerationsOf(layer) {
		if g.Current {
			return g, true
		}
	}
	return Generation{}, false
}

// Generations lists the generations of a layer, newest first, from
// `guix system|home list-generations`, parsing the number, time, label,
// the channels and the "配置文件"/"Config file" path.
func Generations(ctx context.Context, layer Layer) ([]Generation, error) {
	return generations(ctx, layer)
}

// Channels describes the current guix profile from `guix describe`.
func Channels(ctx context.Context) ([]ChannelCommit, error) { return channels(ctx) }

// ParseChannelLock reads the data emitted by guix describe -f channels.
// Invalid literal locks return ErrValidation. Other Scheme expressions
// return ErrUnsupportedShape and carry no statically verified revisions.
func ParseChannelLock(data []byte) ([]ChannelCommit, error) { return parseChannelLock(data) }

// ChannelRevision returns the named channel's commit, or "" when unknown.
func ChannelRevision(channels []ChannelCommit, name string) string {
	for _, channel := range channels {
		if channel.Name == name {
			return channel.Commit
		}
	}
	return ""
}

// Installed lists a profile's packages from `guix package -p PROFILE -I`.
func Installed(ctx context.Context, profile string) ([]InstalledPackage, error) {
	return installed(ctx, profile)
}

// FreeSpace reports the free bytes of the store's file system.
func FreeSpace() (uint64, error) { return freeSpace() }

// ReadParams reads /run/current-system/parameters and the hostname.
func ReadParams() Params { return readParams() }

// UserServices lists the user's Shepherd services from `herd status`.
func UserServices(ctx context.Context) ([]Service, error) { return userServices(ctx) }

// SystemServices lists the system's Shepherd services; it needs the
// privileged helper, so it takes a runner that executes one command.
type Runner interface {
	Run(ctx context.Context, argv []string) ([]byte, error)
}

// SystemServicesOf lists system services through a privileged runner.
func SystemServicesOf(ctx context.Context, r Runner) ([]Service, error) {
	return systemServicesOf(ctx, r)
}

// PowerProfile reads the current power profile.
func PowerProfile(ctx context.Context) (string, error) { return powerProfile(ctx) }

// GuixPath returns the absolute path of the guix that should run the
// pipeline: the user's current profile's binary (~/.config/guix/current/bin/guix)
// when it exists, else the one on PATH.
func GuixPath() string { return guixPath() }
