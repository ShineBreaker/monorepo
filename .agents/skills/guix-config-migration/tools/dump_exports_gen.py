#!/usr/bin/env python3
"""生成 dump_exports.scm：扫描目标仓库全部 use-modules spec，输出 Guile 转储脚本。

用法：
    python3 dump_exports_gen.py <仓库根>
    # 然后按 SKILL.md 第四节执行转储：
    #   guix time-machine -C <lock> -- repl < dump_exports.scm | grep -E '^[0-9]+\\|' > exports.txt
"""
import re
import glob
import sys
import os

REPO = sys.argv[1] if len(sys.argv) > 1 else os.getcwd()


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


def extract_specs(txt):
    """提取全部 use-modules 区域的顶层 spec。"""
    specs = []
    for m in re.finditer(r'\(use-modules\b', txt):
        depth = 0
        i = m.start()
        instr = False
        esc = False
        inner_start = None
        while i < len(txt):
            ch = txt[i]
            if instr:
                if esc:
                    esc = False
                elif ch == '\\':
                    esc = True
                elif ch == '"':
                    instr = False
            elif ch == '"':
                instr = True
            elif ch == '(':
                depth += 1
                if depth == 2 and inner_start is None:
                    inner_start = i
            elif ch == ')':
                if depth == 2 and inner_start is not None:
                    specs.append(txt[inner_start:i + 1])
                    inner_start = None
                depth -= 1
                if depth == 0:
                    break
            i += 1
    return specs


allspecs = set()
for f in glob.glob(REPO + '/**/*.scm', recursive=True):
    if '/tmp/' in f or '/.' in f:
        continue
    try:
        txt = open(f).read()
    except Exception:
        continue
    for sp in extract_specs(txt):
        allspecs.add(re.sub(r'\s+', ' ', sp.strip()))
    for m in re.finditer(r'\(use-package-modules\s+([^)]*)\)', txt):
        for tok in m.group(1).split():
            allspecs.add('(gnu packages %s)' % tok)
    for m in re.finditer(r'\(use-service-modules\s+([^)]*)\)', txt):
        for tok in m.group(1).split():
            allspecs.add('(gnu services %s)' % tok)

specs = sorted(allspecs)
if '(guile)' not in specs:
    specs.append('(guile)')

lines = ['(define specs (list']
for sp in specs:
    lines.append("  '%s" % base_module(sp))
lines.append('))')
lines.append('(for-each')
lines.append(' (lambda (idx spec)')
lines.append('   (let ((mod (catch #t (lambda () (resolve-interface spec)) (lambda _ #f))))')
lines.append('     (if mod')
lines.append('         (module-for-each (lambda (sym var) (format #t "~a|~a\\n" idx sym)) mod)')
lines.append('         (format #t "ERR|~a\\n" idx))))')
lines.append(' (iota (length specs))')
lines.append(' specs)')

open('dump_exports.scm', 'w').write('\n'.join(lines))
open('specs.txt', 'w').write('\n'.join(specs))
print('specs:', len(specs), 'written: dump_exports.scm + specs.txt in cwd')
