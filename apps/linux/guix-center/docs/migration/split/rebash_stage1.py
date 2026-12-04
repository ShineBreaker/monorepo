#!/usr/bin/env python3
"""Stage 1: copy tmp/config.scm to the repo root entry and rebase the
relative paths that local-file / load / home-dotfiles resolve against the
containing file's directory.

Base of the source tree is tmp/, base of the new entry is the repo root, so
every "../x" loses one "..", and every tmp/ sibling gains a "tmp/" prefix.
The tuned-dir form gets a "tmp/" prefix for this stage only; stage 2 moves it
into modules/system/ and rebases it again.
"""
import os, sys

REPO = "/home/brokenshine/Projects/dotfiles/guix/Guix-configs"
SRC = os.path.join(REPO, "tmp/config.scm")
DST = os.path.join(REPO, "config.scm")

REPLACEMENTS = [
    # loads (base moves from tmp/ to the repo root)
    ('(load "../source/machines.scm")', '(load "source/machines.scm")'),
    ('(load "../source/information.scm")', '(load "source/information.scm")'),
    ('(load "../source/files/kernel/linux-cachyos.scm")',
     '(load "source/files/kernel/linux-cachyos.scm")'),
    # local-file arguments (tmp/ siblings gain the tmp/ prefix)
    ('(local-file "clipsync.scm")', '(local-file "tmp/clipsync.scm")'),
    ('(local-file "logind-lock-bridge.scm")', '(local-file "tmp/logind-lock-bridge.scm")'),
    ('(local-file "./smartd.conf")', '(local-file "tmp/smartd.conf")'),
    ('(local-file "./nm-dispatcher-trusted-connection")',
     '(local-file "tmp/nm-dispatcher-trusted-connection")'),
    ('(local-file "./nftables-reconcile")', '(local-file "tmp/nftables-reconcile")'),
    ('(local-file "./mihomo-run")', '(local-file "tmp/mihomo-run")'),
    ('"./nftables.conf"', '"tmp/nftables.conf"'),
    ('(local-file "./v4l2loopback.conf")', '(local-file "tmp/v4l2loopback.conf")'),
    ('(local-file "50-hibernate.rules")', '(local-file "tmp/50-hibernate.rules")'),
    ('(local-file "./mount_options.conf")', '(local-file "tmp/mount_options.conf")'),
    ('(local-file "kanata-laptop.kbd")', '(local-file "tmp/kanata-laptop.kbd")'),
    # cross-repo paths lose one ".."
    ('"../dotfiles/immutable/utilities/.local/bin/winapps-watchdog"',
     '"dotfiles/immutable/utilities/.local/bin/winapps-watchdog"'),
    ('(local-file "../source/files/flatpak/apps.list")',
     '(local-file "source/files/flatpak/apps.list")'),
    ('"../dotfiles/mutable/tools/adhoc-services/.local/bin/adhoc-services"',
     '"dotfiles/mutable/tools/adhoc-services/.local/bin/adhoc-services"'),
    ("(directories '(\"../dotfiles/immutable\"))", '(directories \'("dotfiles/immutable"))'),
    ('"../dotfiles/mutable/tools/secrets/.local/share/secrets-encrypted/"',
     '"dotfiles/mutable/tools/secrets/.local/share/secrets-encrypted/"'),
    # tuned-dir is a machine field written relative to tmp/; from the repo root
    # the tmp/ prefix keeps it pointing at source/files/tuned.
    ("(string-append (machine-required 'tuned-dir)",
     '(string-append "tmp/" (machine-required \'tuned-dir)'),
]

def main():
    text = open(SRC, encoding="utf-8").read()
    for old, new in REPLACEMENTS:
        n = text.count(old)
        if n != 1:
            sys.exit(f"expected 1 occurrence of {old!r}, found {n}")
        text = text.replace(old, new)
    with open(DST, "w", encoding="utf-8") as fh:
        fh.write(text)
    print("wrote", DST, len(text), "bytes")

if __name__ == "__main__":
    main()
