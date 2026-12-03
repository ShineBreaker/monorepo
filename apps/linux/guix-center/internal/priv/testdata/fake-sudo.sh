#!/bin/sh
# Fake sudo for the tests of internal/priv (the client gets its path as
# SudoPath). sudo.mode beside it chooses what it does, sudo.uid is the
# uid it reports as SUDO_UID. The call is appended to sudo.args after a
# line "#call", the first input line read with -S goes to sudo.stdin:
#   nopass     the credential is valid: -n runs the command
#   ok         -n asks for a password; -S reads it and runs the command
#   badpass    every password is wrong
#   nosudoers  the user may not use sudo
d=${0%/*}
printf '#call\n' >> "$d/sudo.args"
for a in "$@"; do printf '%s\n' "$a" >> "$d/sudo.args"; done
read -r mode < "$d/sudo.mode"
S=
while [ $# -gt 0 ]; do
	case "$1" in
	-n) shift ;;
	-S) S=1; shift ;;
	-p) shift 2 ;;
	--) shift; break ;;
	*) break ;;
	esac
done
run() {
	read -r uid < "$d/sudo.uid"
	SUDO_UID=$uid
	export SUDO_UID
	exec "$@"
}
if [ -z "$S" ]; then
	case "$mode" in
	nopass) run "$@" ;;
	*) echo "sudo: a password is required" >&2; exit 1 ;;
	esac
fi
IFS= read -r pw
printf '%s\n' "$pw" > "$d/sudo.stdin"
case "$mode" in
	ok) run "$@" ;;
	badpass) echo "Sorry, try again." >&2; echo "sudo: 1 incorrect password attempt" >&2; exit 1 ;;
	nosudoers) echo "user is not in the sudoers file.  This incident will be reported." >&2; exit 1 ;;
	*) echo "fake sudo: unexpected mode $mode" >&2; exit 125 ;;
esac
