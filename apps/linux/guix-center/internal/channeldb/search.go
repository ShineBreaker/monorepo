// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package channeldb

import (
	"sort"
	"strings"
)

type rankedHit struct {
	hit     Hit
	rank    int
	name    string
	channel string
	version string
}

func search(idx []*Index, query, kind string, limit int) []Hit {
	q := strings.ToLower(strings.TrimSpace(query))
	if q == "" {
		return nil
	}
	packages, services := searchKinds(kind)
	var hits []rankedHit
	if packages {
		for _, index := range idx {
			if index == nil {
				continue
			}
			for i := range index.Packages {
				pkg := &index.Packages[i]
				rank, ok := packageRank(pkg, q)
				if !ok {
					continue
				}
				hits = append(hits, rankedHit{
					hit:     Hit{Package: pkg},
					rank:    rank,
					name:    strings.ToLower(pkg.Name),
					channel: strings.ToLower(pkg.Channel),
					version: pkg.Version,
				})
			}
		}
	}
	if services {
		for _, index := range idx {
			if index == nil {
				continue
			}
			for i := range index.Services {
				svc := &index.Services[i]
				rank, ok := serviceRank(svc, q)
				if !ok {
					continue
				}
				hits = append(hits, rankedHit{
					hit:     Hit{Service: svc},
					rank:    rank,
					name:    strings.ToLower(svc.Name),
					channel: strings.ToLower(svc.Channel),
				})
			}
		}
	}
	sort.SliceStable(hits, func(i, j int) bool {
		if hits[i].rank != hits[j].rank {
			return hits[i].rank < hits[j].rank
		}
		if hits[i].name != hits[j].name {
			return hits[i].name < hits[j].name
		}
		if hits[i].channel != hits[j].channel {
			return hits[i].channel < hits[j].channel
		}
		return hits[i].version < hits[j].version
	})
	if limit > 0 && len(hits) > limit {
		hits = hits[:limit]
	}
	out := make([]Hit, len(hits))
	for i, hit := range hits {
		out[i] = hit.hit
	}
	return out
}

func searchKinds(kind string) (packages, services bool) {
	switch strings.ToLower(strings.TrimSpace(kind)) {
	case "", "all", "any":
		return true, true
	case "package", "packages":
		return true, false
	case "service", "services":
		return false, true
	default:
		return false, false
	}
}

func packageRank(pkg *Package, q string) (int, bool) {
	name := strings.ToLower(pkg.Name)
	switch {
	case name == q:
		return 0, true
	case strings.HasPrefix(name, q):
		return 1, true
	case strings.Contains(name, q):
		return 2, true
	case strings.Contains(strings.ToLower(pkg.Synopsis), q):
		return 3, true
	default:
		return 0, false
	}
}

func serviceRank(svc *Service, q string) (int, bool) {
	name := strings.ToLower(svc.Name)
	typeName := name + "-service-type"
	config := strings.ToLower(svc.ConfigType)
	desc := strings.ToLower(svc.Description)
	switch {
	case name == q || typeName == q || config == q:
		return 0, true
	case strings.HasPrefix(name, q) || strings.HasPrefix(typeName, q) || strings.HasPrefix(config, q):
		return 1, true
	case strings.Contains(name, q):
		return 2, true
	case strings.Contains(config, q):
		return 3, true
	case desc != "" && strings.Contains(desc, q):
		return 4, true
	default:
		return 0, false
	}
}

func searchPackages(idx []*Index, query string, limit int) []Package {
	hits := search(idx, query, KindPackages, limit)
	out := make([]Package, 0, len(hits))
	for _, hit := range hits {
		if hit.Package != nil {
			out = append(out, *hit.Package)
		}
	}
	return out
}

func searchServices(idx []*Index, query string, limit int) []Service {
	hits := search(idx, query, KindServices, limit)
	out := make([]Service, 0, len(hits))
	for _, hit := range hits {
		if hit.Service != nil {
			out = append(out, *hit.Service)
		}
	}
	return out
}

func (index *Index) ensureLookup() *indexLookup {
	lk := index.lookup
	if lk == nil {
		return nil
	}
	lk.once.Do(func() {
		lk.pkgCount = len(index.Packages)
		lk.pkgByName = make(map[string]int, len(index.Packages))
		for i := range index.Packages {
			name := index.Packages[i].Name
			if _, exists := lk.pkgByName[name]; !exists {
				lk.pkgByName[name] = i
			}
		}
		lk.svcCount = len(index.Services)
		lk.svcSchema = make(map[string]int, len(index.Services)*2)
		lk.svcExt = make(map[string]int, len(index.Services)*2)
		add := func(m map[string]int, key string, i int) {
			if key == "" {
				return
			}
			k := strings.ToLower(key)
			if _, exists := m[k]; !exists {
				m[k] = i
			}
		}
		for i := range index.Services {
			svc := &index.Services[i]
			target := lk.svcExt
			if svc.ConfigType != "" {
				target = lk.svcSchema
				add(target, svc.ConfigType, i)
			}
			add(target, svc.Name, i)
			add(target, svc.Name+"-service-type", i)
		}
	})
	return lk
}

func lookupService(idx []*Index, name string) (*Service, bool) {
	name = strings.TrimSpace(name)
	if name == "" {
		return nil, false
	}
	base := strings.TrimSuffix(name, "-service-type")
	base = strings.TrimSuffix(base, "-configuration")
	nameL := strings.ToLower(name)
	baseL := strings.ToLower(base)
	baseCfgL := baseL + "-configuration"
	var extension *Service
	for _, index := range idx {
		if index == nil {
			continue
		}
		if lk := index.ensureLookup(); lk != nil && lk.svcCount == len(index.Services) && lk.svcSchema != nil {
			best := -1
			for _, k := range []string{nameL, baseCfgL, baseL} {
				if pos, ok := lk.svcSchema[k]; ok && (best < 0 || pos < best) {
					best = pos
				}
			}
			if best >= 0 {
				return &index.Services[best], true
			}
			if extension == nil {
				bestExt := -1
				for _, k := range []string{nameL, baseL} {
					if pos, ok := lk.svcExt[k]; ok && (bestExt < 0 || pos < bestExt) {
						bestExt = pos
					}
				}
				if bestExt >= 0 {
					extension = &index.Services[bestExt]
				}
			}
			continue
		}
		for i := range index.Services {
			svc := &index.Services[i]
			if !serviceMatches(svc, name, base) {
				continue
			}
			// 同名既有记录 schema 又有扩展条目时，带 schema 的条目优先。
			if svc.ConfigType != "" {
				return svc, true
			}
			if extension == nil {
				extension = svc
			}
		}
	}
	if extension != nil {
		return extension, true
	}
	return nil, false
}

// serviceMatches compares a service with a requested name. An extension
// entry has an empty ConfigType, which must not match an empty name.
func serviceMatches(svc *Service, name, base string) bool {
	if svc.ConfigType != "" &&
		(strings.EqualFold(svc.ConfigType, name) || strings.EqualFold(svc.ConfigType, base+"-configuration")) {
		return true
	}
	return strings.EqualFold(svc.Name+"-service-type", name) || strings.EqualFold(svc.Name, base)
}
