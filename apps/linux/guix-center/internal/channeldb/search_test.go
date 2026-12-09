package channeldb

import "testing"

func TestSearchRanking(t *testing.T) {
	idx := []*Index{{
		Packages: []Package{
			{Name: "grep", Synopsis: "regular expression search", Channel: "guix"},
			{Name: "ripgrep-all", Synopsis: "search everything", Channel: "guix"},
			{Name: "agrep", Synopsis: "ripgrep-like fuzzy grep", Channel: "guix"},
			{Name: "RipGrep", Version: "15", Channel: "other"},
			{Name: "ripgrep", Version: "14", Channel: "guix"},
		},
		Services: []Service{
			{Name: "demo", ConfigType: "demo-configuration", Channel: "mini"},
			{Name: "demo-ng", ConfigType: "demo-ng-configuration", Channel: "mini"},
			{Name: "other", ConfigType: "other-configuration", Channel: "mini"},
		},
	}}

	pkgs := SearchPackages(idx, "ripgrep", 10)
	var names []string
	for _, pkg := range pkgs {
		names = append(names, pkg.Name)
	}
	want := []string{"ripgrep", "RipGrep", "ripgrep-all", "agrep"}
	if len(names) != len(want) {
		t.Fatalf("搜索结果 = %v, 想要 %v", names, want)
	}
	for i := range want {
		if names[i] != want[i] {
			t.Fatalf("搜索结果 = %v, 想要 %v", names, want)
		}
	}

	if got := SearchPackages(idx, "RIP", 2); len(got) != 2 {
		t.Fatalf("limit 2 返回 %d 条", len(got))
	}
	if got := SearchPackages(idx, "fuzzy", 10); len(got) != 1 || got[0].Name != "agrep" {
		t.Fatalf("synopsis 搜索 = %+v", got)
	}
}

func TestSearchServicesAndLookup(t *testing.T) {
	idx := []*Index{{
		Channel: "mini",
		Services: []Service{
			{Name: "web", ConfigType: "web-configuration"},
			{Name: "web-extra", ConfigType: "web-extra-configuration"},
		},
	}}
	got := SearchServices(idx, "web", 10)
	if len(got) != 2 || got[0].Name != "web" || got[1].Name != "web-extra" {
		t.Fatalf("服务搜索 = %+v", got)
	}

	for _, name := range []string{"web", "web-configuration", "web-service-type", "WEB"} {
		svc, ok := LookupService(idx, name)
		if !ok || svc.Name != "web" {
			t.Fatalf("LookupService(%q) = %+v, %v", name, svc, ok)
		}
	}
	if _, ok := LookupService(idx, "missing"); ok {
		t.Fatal("不存在的服务被找到")
	}
}

func TestSearchMixed(t *testing.T) {
	idx := []*Index{{
		Packages: []Package{{Name: "demo-tool"}},
		Services: []Service{{Name: "demo", ConfigType: "demo-configuration"}},
	}}
	hits := Search(idx, "demo", "all", 10)
	if len(hits) != 2 {
		t.Fatalf("混合搜索结果 = %d: %+v", len(hits), hits)
	}
	if hits[0].Service == nil || hits[0].Service.Name != "demo" {
		t.Fatalf("第一条应是名字完全相等的服务: %+v", hits[0])
	}
	if hits[1].Package == nil || hits[1].Package.Name != "demo-tool" {
		t.Fatalf("第二条应是前缀匹配的包: %+v", hits[1])
	}
}

func TestSearchExtensionServiceTypes(t *testing.T) {
	idx := []*Index{{
		Channel: "ext",
		Services: []Service{
			{Name: "etc", Module: "gnu services", Description: "Populate /etc.", Extension: true},
			{Name: "home-files", Module: "gnu home services", Description: "Populate the home directory.", Extension: true},
			{Name: "activation", Module: "gnu services activation", Description: "Activate installed packages.", Extension: true},
			{Name: "shepherd-root", Module: "gnu services shepherd", Description: "The root Shepherd service.", Extension: true},
			{Name: "home-environment-variables", Module: "gnu home services", Description: "Environment variables for the home session.", Extension: true},
		},
	}}
	for _, query := range []string{"etc", "home-files", "activation", "shepherd-root", "home-environment-variables"} {
		t.Run(query, func(t *testing.T) {
			got := SearchServices(idx, query, 10)
			if len(got) != 1 {
				t.Fatalf("搜索 %q = %+v", query, got)
			}
			if !got[0].Extension || got[0].ConfigType != "" {
				t.Fatalf("搜索 %q = %+v，想要扩展服务条目", query, got[0])
			}
		})
	}
	if got := SearchServices(idx, "populate", 10); len(got) != 2 {
		t.Fatalf("描述搜索 = %+v", got)
	}
	if svc, ok := LookupService(idx, "etc-service-type"); !ok || svc.Name != "etc" || !svc.Extension {
		t.Fatalf("LookupService(etc-service-type) = %+v, %v", svc, ok)
	}
}

func TestLookupPrefersRecordOverExtension(t *testing.T) {
	idx := []*Index{{
		Services: []Service{
			{Name: "openssh", Module: "gnu services ssh", Description: "extension", Extension: true},
			{Name: "openssh", ConfigType: "openssh-configuration", Module: "gnu services ssh", Fields: []ServiceField{{Name: "port"}}},
		},
	}}
	svc, ok := LookupService(idx, "openssh-service-type")
	if !ok || svc.ConfigType != "openssh-configuration" || len(svc.Fields) != 1 {
		t.Fatalf("LookupService = %+v, %v", svc, ok)
	}
	if _, ok := LookupService([]*Index{{Services: []Service{{Name: "etc", Extension: true}}}}, "-configuration"); ok {
		t.Fatal("空 ConfigType 匹配了空名称")
	}
}
