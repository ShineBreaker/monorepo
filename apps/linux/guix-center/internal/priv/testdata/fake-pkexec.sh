#!/bin/sh
# Fake pkexec for the tests of internal/priv. The test copies it into a
# directory as "pkexec"; the file pkexec.mode beside it chooses what it
# does, and pkexec.uid is the uid it reports as PKEXEC_UID. The call is
# appended to pkexec.args after a line "#call":
#   ok         run the program like pkexec does after authentication
#   noagent    fail like polkit without an authentication agent
#   authority  fail like polkit whose daemon cannot be reached
#   dismissed  fail like a dismissed dialog
#   notauth    fail like a refused authorization
d=${0%/*}
printf '#call\n' >> "$d/pkexec.args"
for a in "$@"; do printf '%s\n' "$a" >> "$d/pkexec.args"; done
read -r mode < "$d/pkexec.mode"
case "$mode" in
	ok)
		while [ $# -gt 0 ]; do
			case "$1" in -*) shift ;; *) break ;; esac
		done
		read -r uid < "$d/pkexec.uid"
		PKEXEC_UID=$uid
		export PKEXEC_UID
		exec "$@"
		;;
	noagent) echo "Error executing command as another user: No authentication agent found." >&2; exit 126 ;;
	authority) echo "Error getting authority: Could not connect: No such file or directory" >&2; exit 126 ;;
	dismissed) echo "Error executing command as another user: Request dismissed" >&2; exit 126 ;;
	notauth) echo "Error executing command as another user: Not authorized" >&2; exit 126 ;;
	*) echo "fake pkexec: unknown mode $mode" >&2; exit 125 ;;
esac
