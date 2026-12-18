#!/usr/bin/env python3
"""G2 导入生成器：为每个文件生成词法自足的 use-modules 块。

用法：
    python3 dump_exports_gen.py <仓库根>   # 生成 specs.txt + dump_exports.scm
    # time-machine repl 转储 → exports.txt（与 specs.txt 索引对齐）
    GC_MIGRATION_WORK=<工作目录> python3 gen_imports.py <仓库根>

G2 导入生成器：为每个文件生成词法自足的 use-modules 块。

方法：
1. 收集文件的自由符号（去注释、去 use-modules 区域、含字符串内符号——
   specifications 运行时按字符串查符号）。
2. 减去：本文件 define 名、仓库内其他 define 名（它们不是模块导入）、
   (guile) 核心绑定、lambda 形参（启发式）。
3. 对每个剩余符号在导出表里找提供者。
   - 唯一提供者：选用。
   - 多提供者：若原文件的 use-modules 含其中任一，保留原文件中的全部
     提供者（保持遮蔽语义与顺序）；否则选第一个字典序并记入审查清单。
   - 无提供者：记入未解析清单（可能是漏网 define、宏生成的符号或错误）。
4. 输出每文件的导入清单（保持原相对顺序），供重写器使用。
"""
import re, glob, os, sys, json

REPO = sys.argv[1] if len(sys.argv) > 1 else '/home/brokenshine/Projects/dotfiles/guix/Guix-configs'

WORK = os.environ.get('GC_MIGRATION_WORK', '/tmp')
specs = open(WORK + '/specs.txt').read().strip().split('\n')

def base_module(sp):
    s = sp.strip()
    if s.startswith('(('):
        d = 0
        for i, ch in enumerate(s):
            if ch == '(':
                d += 1
            elif ch == ')':
                d -= 1
                if d == 1:
                    return s[1:i+1]
    return s

exp = {}
for ln in open(WORK + '/exports.txt'):
    i, _, sym = ln.strip().partition('|')
    exp.setdefault(int(i), set()).add(sym)
mod_exports = {}
for idx, sp in enumerate(specs):
    mod_exports[base_module(sp)] = exp.get(idx, set())
guile_core = mod_exports.get('(guile)', set())

# spec 归属的正则（use-package-modules 展开用）
def expand_package_module(name):
    return '(gnu packages %s)' % name
def expand_service_module(name):
    return '(gnu services %s)' % name

IDENT = re.compile(r"[a-zA-Z%<>=?!+*/_][a-zA-Z0-9%<>=?!+*/_.':*-]*")

def strip_comments_only(txt):
    out = list(txt)
    i = 0; n = len(txt)
    instr = False; esc = False
    while i < n:
        ch = txt[i]
        if instr:
            if esc: esc = False
            elif ch == '\\': esc = True
            elif ch == '"': instr = False
            i += 1
        elif ch == '"':
            instr = True; i += 1
        elif ch == ';':
            while i < n and txt[i] != '\n':
                out[i] = ' '
                i += 1
        elif ch == '#' and i + 1 < n and txt[i+1] == '|':
            out[i] = out[i+1] = ' '
            i += 2
            depth = 1
            while i < n and depth:
                if txt[i] == '#' and i+1 < n and txt[i+1] == '|':
                    depth += 1; out[i] = out[i+1] = ' '; i += 2
                elif txt[i] == '|' and i+1 < n and txt[i+1] == '#':
                    depth -= 1; out[i] = out[i+1] = ' '; i += 2
                else:
                    if out[i] != '\n': out[i] = ' '
                    i += 1
        else:
            i += 1
    return ''.join(out)

def find_regions(txt, heads=('use-modules', 'use-package-modules', 'use-service-modules')):
    regions = []
    for head in heads:
        for m in re.finditer(r'\(' + head + r'\b', txt):
            depth = 0; i = m.start(); instr = False; esc = False
            while i < len(txt):
                ch = txt[i]
                if instr:
                    if esc: esc = False
                    elif ch == '\\': esc = True
                    elif ch == '"': instr = False
                elif ch == '"': instr = True
                elif ch == '(':
                    depth += 1
                elif ch == ')':
                    depth -= 1
                    if depth == 0:
                        regions.append((m.start(), i + 1, head))
                        break
                i += 1
    regions.sort()
    return regions

def parse_use_module_specs(region_txt, head):
    if head != 'use-modules':
        return []
    out = []
    depth = 0; instr = False; esc = False
    i = len('(use-modules')
    while i < len(region_txt):
        ch = region_txt[i]
        if instr:
            if esc: esc = False
            elif ch == '\\': esc = True
            elif ch == '"': instr = False
        elif ch == '"': instr = True
        elif ch == '(':
            depth += 1
            if depth == 1:
                begin = i
        elif ch == ')':
            if depth == 1:
                out.append(region_txt[begin:i+1].strip())
            depth -= 1
        i += 1
    return out

def collect_original_providers(path, txt, regions):
    """原文件导入的模块集合（含 use-package-modules 展开的猜测），按出现顺序。"""
    ordered = []
    for st, en, head in regions:
        rtxt = txt[st:en]
        if head == 'use-modules':
            for sp in parse_use_module_specs(rtxt, head):
                b = base_module(sp)
                if b not in ordered:
                    ordered.append(b)
        else:
            # use-package-modules font xorg → (gnu packages font) (gnu packages xorg)
            body = rtxt[len('(' + head):-1]
            for tok in body.split():
                if tok.startswith('('):
                    continue
                if head == 'use-package-modules':
                    m = expand_package_module(tok)
                else:
                    m = expand_service_module(tok)
                if m not in ordered:
                    ordered.append(m)
    return ordered

def file_defines(txt):
    return set(re.findall(r'\((?:define\*?|define-public)\s+(?:\(([^\s)]+)|([^\s)]+))', txt) and
               [a or b for a, b in re.findall(r'\((?:define\*?|define-public)\s+(?:\(([^\s)]+)|([^\s)]+))', txt)])

def lambda_params(masked):
    out = set()
    for m in re.finditer(r'\((?:lambda\*?)\s*\(([^)]*)\)', masked):
        for tok in m.group(1).split():
            if re.match(r'^[a-zA-Z%<>=?!+*/_][a-zA-Z0-9%<>=?!+*/_.*-]*$', tok):
                out.add(tok)
    return out

def analyze_file(path, repo_defines):
    txt = open(path).read()
    regions = find_regions(txt)
    masked = strip_comments_only(txt)
    mchars = list(masked)
    for st, en, head in regions:
        for i in range(st, en):
            if mchars[i] != '\n':
                mchars[i] = ' '
    masked2 = ''.join(mchars)
    syms = set(IDENT.findall(masked2))
    # 减去非模块符号
    syms -= file_defines(txt)
    syms -= repo_defines
    syms -= guile_core
    syms -= lambda_params(masked2)
    syms = {s for s in syms if not s.startswith('#')}
    original = collect_original_providers(path, txt, regions)
    needed = {}
    unresolved = []
    multi_review = []
    for sym in sorted(syms):
        providers = [m for m, es in mod_exports.items() if sym in es]
        if not providers:
            unresolved.append(sym)
            continue
        if len(providers) > 1:
            kept = [m for m in original if m in providers]
            if kept:
                for k in kept:
                    needed.setdefault(k, set()).add(sym)
                multi_review.append((sym, kept, 'kept-original'))
            else:
                pick = sorted(providers)[0]
                needed.setdefault(pick, set()).add(sym)
                multi_review.append((sym, [pick], 'picked-first'))
        else:
            needed.setdefault(providers[0], set()).add(sym)
    # 顺序：原有顺序优先，新增排后
    order = []
    for m in original:
        if m in needed and m not in order:
            order.append(m)
    for m in sorted(needed):
        if m not in order:
            order.append(m)
    # (gnu)/(srfi)/(ice-9) 一律保留（宏面与语法面，归因不可靠）
    for m in original:
        if (m == '(gnu)' or m.startswith('(srfi') or m.startswith('(ice-9')) and m not in order:
            order.append(m)
    return {
        'file': os.path.relpath(path, REPO),
        'imports': order,
        'unresolved': sorted(unresolved),
        'multi': multi_review,
    }

# 收集仓库全部 define 名
def scan_repo_defines(files):
    allsyms = set()
    for f in files:
        if os.path.exists(f):
            txt = open(f).read()
            for m in re.finditer(r'\((?:define\*?|define-public)\s+(?:\(([a-zA-Z%<>=?!+*/_][^\s)]*)|([a-zA-Z%<>=?!+*/_][^\s)]*))', txt):
                allsyms.add(m.group(1) or m.group(2))
    return allsyms

targets = []
for pat in ['modules/**/*.scm', 'lib/**/*.scm', 'packages/*.scm']:
    targets += glob.glob(REPO + '/' + pat, recursive=True)
targets += [REPO + '/config.scm', REPO + '/home.scm', REPO + '/machines.scm',
            REPO + '/source/information.scm']
targets = [t for t in targets if os.path.exists(t)]
repo_defines = scan_repo_defines(targets)

report = [analyze_file(t, repo_defines) for t in sorted(targets)]
json.dump(report, open(WORK + '/imports-report.json', 'w'), ensure_ascii=False, indent=1)
n_unres = sum(len(r['unresolved']) for r in report)
print('files:', len(report), 'unresolved syms:', n_unres)
for r in report:
    if r['unresolved']:
        print(r['file'], 'unresolved:', r['unresolved'][:8])
