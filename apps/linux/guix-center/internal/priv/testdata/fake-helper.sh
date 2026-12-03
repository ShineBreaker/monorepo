#!/bin/sh
# Fake guix-center-helper for the tests of internal/priv. It records its
# arguments in helper.args, prints the request file, sleeps helper.sleep
# seconds when that file exists, and exits with helper.exit, or 0 when
# absent.
d=${0%/*}
printf '%s\n' "$@" > "$d/helper.args"
while IFS= read -r line || [ -n "$line" ]; do
	printf '%s\n' "$line"
done < "$2"
if [ -f "$d/helper.sleep" ]; then
	read -r s < "$d/helper.sleep"
	sleep "$s"
fi
code=0
if [ -f "$d/helper.exit" ]; then
	read -r code < "$d/helper.exit"
fi
exit "$code"
