// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import (
	"os"
	"regexp"
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

const (
	defaultParametersPath = "/run/current-system/parameters"
	defaultHostnamePath   = "/etc/hostname"
	defaultTimezonePath   = "/etc/timezone"
	defaultSystemConfig   = "/run/current-system/configuration.scm"
)

var timezoneField = regexp.MustCompile(`(?m)\(timezone\s+"([^"]*)"\)`)

func readParams() Params {
	return readParamsFrom(defaultParametersPath, defaultHostnamePath, defaultTimezonePath, defaultSystemConfig)
}

func readParamsFrom(parametersPath, hostnamePath, timezonePath, configPath string) Params {
	var params Params
	if data, err := os.ReadFile(parametersPath); err == nil {
		if parsed, err := parseParams(data); err == nil {
			params = parsed
		}
	}
	if data, err := os.ReadFile(hostnamePath); err == nil {
		params.HostName = strings.TrimSpace(string(data))
	}
	if data, err := os.ReadFile(timezonePath); err == nil {
		params.Timezone = strings.TrimSpace(string(data))
	}
	if params.Timezone == "" {
		if data, err := os.ReadFile(configPath); err == nil {
			if match := timezoneField.FindSubmatch(data); match != nil {
				params.Timezone = string(match[1])
			}
		}
	}
	return params
}

// parseParams reads a boot-parameters form with internal/sexp.
func parseParams(data []byte) (Params, error) {
	if strings.TrimSpace(string(data)) == "" {
		return Params{}, nil
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return Params{}, err
	}
	boot := src.Root
	if boot.Find("boot-parameters") != nil {
		boot = boot.Find("boot-parameters")
	}
	params := Params{
		Label:      fieldString(boot, "label"),
		RootDevice: fieldString(boot, "root-device"),
		Kernel:     fieldString(boot, "kernel"),
		Initrd:     fieldString(boot, "initrd"),
		Bootloader: fieldString(boot, "bootloader-name"),
		Locale:     fieldString(boot, "locale"),
	}
	if field := boot.Find("kernel-arguments"); field != nil {
		forms := field.Forms()
		if len(forms) < 2 {
			return params, nil
		}
		arguments := forms[1]
		for _, item := range arguments.Forms() {
			switch item.Kind {
			case sexp.String:
				if v, ok := item.Value(); ok {
					params.KernelArguments = append(params.KernelArguments, v)
				}
			case sexp.Symbol:
				params.KernelArguments = append(params.KernelArguments, item.Text)
			}
		}
	}
	return params, nil
}

// fieldString is the string or symbol after the field named name.
func fieldString(list *sexp.Node, name string) string {
	field := list.Find(name)
	if field == nil {
		return ""
	}
	forms := field.Forms()
	if len(forms) < 2 {
		return ""
	}
	switch forms[1].Kind {
	case sexp.String:
		v, _ := forms[1].Value()
		return v
	case sexp.Symbol, sexp.Number:
		return forms[1].Text
	}
	return ""
}
