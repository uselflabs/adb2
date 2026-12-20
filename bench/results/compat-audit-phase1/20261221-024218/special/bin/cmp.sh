#!/bin/sh
out=$("$@"); l=$(echo "$out" | sed -n 's/^launcher=//p'); p=$(echo "$out" | sed -n 's/^stockpid=//p')
[ "$l" = "$p" ] && echo "EQUAL" || echo "DIFFERENT"
