// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package guixstate

import (
	"os"
	"regexp"
	"strings"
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

func parseParams(data []byte) (Params, error) {
	if strings.TrimSpace(string(data)) == "" {
		return Params{}, nil
	}
	root, err := parseSexp(data)
	if err != nil {
		return Params{}, err
	}
	boot := root
	if len(root.list) > 0 && root.list[0].atom != "boot-parameters" {
		boot = fieldValue(root, "boot-parameters")
	}
	if boot == nil {
		return Params{}, nil
	}
	params := Params{
		Label:      fieldString(boot, "label"),
		RootDevice: fieldString(boot, "root-device"),
		Kernel:     fieldString(boot, "kernel"),
		Initrd:     fieldString(boot, "initrd"),
		Bootloader: fieldString(boot, "bootloader-name"),
		Locale:     fieldString(boot, "locale"),
	}
	if arguments := fieldValue(boot, "kernel-arguments"); arguments != nil {
		for _, item := range arguments.list {
			if item.atom != "" {
				params.KernelArguments = append(params.KernelArguments, item.atom)
			}
		}
	}
	return params, nil
}

func fieldValue(list *sexpValue, name string) *sexpValue {
	if list == nil {
		return nil
	}
	for _, item := range list.list {
		if len(item.list) > 0 && item.list[0].atom == name {
			if len(item.list) > 1 {
				return item.list[1]
			}
			return &sexpValue{}
		}
	}
	return nil
}

func fieldString(list *sexpValue, name string) string {
	value := fieldValue(list, name)
	if value == nil {
		return ""
	}
	return value.atom
}
